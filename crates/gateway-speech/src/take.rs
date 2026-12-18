//! A take's transcript logic, ported from Vinnie's
//! `stt/api/src/take.rs` and `stt/api/src/take/`: the kept audio and its
//! 30-second limit (`pcm`), the interim text split into finalized, agreed
//! and tentative parts (`interim`, `live_prefix`, `window`), where
//! agreed text never shrinks, the token agreement that lines up overlapping
//! passes ([`agreement`]), the take's settled text and failures ([`state`]),
//! and the accurate passes over each closed stretch and at commit
//! (`finalization`, `final_decode`, `final_outcome`).

mod agreement;
mod finalization;
mod state;
mod window;

pub(crate) use self::agreement::token_spans;
#[cfg(test)]
use self::finalization::FINAL_SEGMENT_CAPACITY;
#[cfg(test)]
use self::finalization::FinalCommand;
use self::finalization::FinalPipeline;
#[cfg(test)]
use self::finalization::FinalSegmentOwner;
use self::finalization::append_releasing;
#[cfg(test)]
use self::finalization::run_final_pipeline;
use self::finalization::spawn_final_pipeline;
use crate::audio::SessionError;
#[cfg(test)]
use crate::engine::SpeechDetector;
use crate::engine::SpeechError;
use crate::runtime::Lease;
use std::sync::Arc;
use std::sync::Mutex;

pub(crate) use self::state::TakeFailure;
use self::state::TakeState;
use self::window::WholeWindowState;
/// All mutable and immutable state belonging to one speech take.
#[derive(Debug)]
pub(crate) struct Take {
    guidance: Arc<[String]>,
    state: Arc<TakeState>,
    whole_window: Arc<Mutex<WholeWindowState>>,
    final_pipeline: Option<FinalPipeline>,
}

impl Take {
    /// A take that classifies with its runtime's Silero detector and runs
    /// its accurate passes on the runtime's final worker. Spawns the
    /// accurate passes' task: call it inside the Tokio runtime.
    ///
    /// # Errors
    /// Returns the [`SpeechError`] when the detector does not open, after
    /// logging it; the take does not start.
    #[cfg(test)]
    pub(crate) fn new(guidance: Vec<String>, engine: Lease) -> Result<Self, SpeechError> {
        Self::new_notifying(guidance, engine, None)
    }

    pub(crate) fn new_notifying(
        guidance: Vec<String>,
        engine: Lease,
        notify: Option<Arc<tokio::sync::Notify>>,
    ) -> Result<Self, SpeechError> {
        let detector = engine.speech_detector().inspect_err(|error| {
            tracing::warn!(%error, "the take's Silero speech detector did not open; the take fails");
        })?;
        Ok(Self::with_state(
            guidance,
            Some(engine),
            TakeState::with_detector(detector),
            notify,
        ))
    }

    /// A take that failed with `failure` before it started: it classifies
    /// nothing and runs no final pass.
    pub(crate) fn failed(guidance: Vec<String>, failure: TakeFailure) -> Self {
        Self::with_state(guidance, None, TakeState::failed(failure), None)
    }

    fn with_state(
        guidance: Vec<String>,
        engine: Option<Lease>,
        state: TakeState,
        notify: Option<Arc<tokio::sync::Notify>>,
    ) -> Self {
        let guidance = Arc::<[String]>::from(guidance);
        let state = Arc::new(state);
        let whole_window = Arc::new(Mutex::new(WholeWindowState::default()));
        let final_pipeline = engine.map(|engine| {
            spawn_final_pipeline(
                engine,
                Arc::clone(&guidance),
                Arc::clone(&state),
                Arc::clone(&whole_window),
                notify,
            )
        });
        Self {
            guidance,
            state,
            whole_window,
            final_pipeline,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_pcm_limit(
        guidance: Vec<String>,
        engine: Option<Lease>,
        limit: usize,
    ) -> Self {
        Self::with_state(guidance, engine, TakeState::with_pcm_limit(limit), None)
    }

    #[cfg(test)]
    pub(crate) fn with_detector(
        guidance: Vec<String>,
        engine: Option<Lease>,
        detector: Box<dyn SpeechDetector>,
    ) -> Self {
        Self::with_state(guidance, engine, TakeState::with_detector(detector), None)
    }

    /// A take without a runtime, which detects speech by loudness.
    #[cfg(test)]
    pub(crate) fn without_final(guidance: Vec<String>) -> Self {
        Self::with_state(guidance, None, TakeState::default(), None)
    }

    pub(crate) fn guidance(&self) -> &[String] {
        &self.guidance
    }

    /// Appends `samples` and classifies them. A detector error is logged and
    /// fails the take; the text finalized before it stays.
    pub(crate) fn append(&self, samples: Vec<f32>) -> Result<(), SessionError> {
        append_releasing(&self.state, samples)?;
        if let Err(error) = self.state.classify(self.final_pipeline.is_some()) {
            tracing::warn!(%error, "the take's Silero speech detector failed; the take fails");
            self.state.record_failure(TakeFailure::Speech(error));
        }
        Ok(())
    }

    pub(crate) fn submit_closed_segments(&self) {
        if let Some(pipeline) = &self.final_pipeline {
            pipeline.submit_closed_segments(&self.state);
        }
    }

    #[cfg(test)]
    fn consumed(&self) -> u64 {
        TakeState::lock(&self.state.segmenter).consumed()
    }

    pub(crate) fn finalized(&self) -> String {
        self.state.finalized()
    }

    /// The absolute sample range of audio the take still holds, for logs.
    pub(crate) fn retained_range(&self) -> std::ops::Range<u64> {
        let buffer = TakeState::lock(&self.state.buffer);
        buffer.origin()..buffer.end()
    }

    /// `_word_ends` holds where each word of `hypothesis` ends, in samples
    /// from `window_start`, or nothing when the decode timed no words. A tail
    /// the fast pass repeated from the silence after speech is cut first, and
    /// a hypothesis left empty changes nothing, like an empty decode. The
    /// finalized range comes from the same live prefix as the snapshot's
    /// finalized part. An accepted hypothesis also tells the segmenter
    /// whether it ends a sentence.
    pub(crate) fn next_window_snapshot(
        &self,
        hypothesis: &str,
        _word_ends: &[u64],
        segment_start: u64,
        window_start: u64,
        window_end: u64,
    ) -> Option<(InterimSnapshot, FinalizedRange)> {
        let live_prefix = self.state.live_prefix_snapshot();
        let speech = TakeState::lock(&self.state.segmenter).speech_before(window_end);
        let mut window = TakeState::lock(&self.whole_window);
        let spoken = speech.map_or_else(
            || hypothesis.into(),
            |speech| window.spoken(&live_prefix, window_start, hypothesis, speech),
        );
        let hypothesis = spoken.text();
        if hypothesis.is_empty() {
            return None;
        }
        let update = window.try_next(
            &live_prefix,
            segment_start,
            window_start,
            window_end,
            spoken,
        );
        drop(window);
        let Ok(snapshot) = update else {
            self.state.record_failure(TakeFailure::HypothesisCapacity);
            return None;
        };
        let snapshot = snapshot?;
        TakeState::lock(&self.state.segmenter)
            .set_sentence_end(segment_start, ends_sentence(hypothesis));
        Some((snapshot, live_prefix.finalized_range()))
    }

    /// The snapshot recomposed without a new hypothesis once final outcomes
    /// have landed beyond the first `seen`, or `None` while none has.
    pub(crate) fn refreshed_snapshot(
        &self,
        seen: u64,
    ) -> Option<(InterimSnapshot, FinalizedRange)> {
        if self.state.applied_outcomes() == seen {
            return None;
        }
        let live_prefix = self.state.live_prefix_snapshot();
        let snapshot = TakeState::lock(&self.whole_window).refresh(&live_prefix);
        Some((snapshot, live_prefix.finalized_range()))
    }

    #[cfg(test)]
    fn record_finalized(&self, result: Result<String, SpeechError>) {
        self.state.record_finalized(result, None);
    }

    #[cfg(test)]
    pub(crate) fn record_finalized_through(&self, text: &str, samples: Option<u64>) {
        self.state.record_finalized(Ok(text.to_owned()), samples);
    }

    #[cfg(test)]
    pub(crate) fn record_failure(&self, failure: TakeFailure) {
        self.state.record_failure(failure);
    }

    pub(crate) fn pending_failure(&self) -> Option<Arc<TakeFailure>> {
        self.state.pending_failure()
    }

    #[cfg(test)]
    pub(crate) fn pending_final_segments(&self) -> usize {
        self.final_pipeline
            .as_ref()
            .map_or(0, FinalPipeline::pending_segments)
    }

    /// The samples finalized, and the forced range awaiting its successor.
    #[cfg(test)]
    pub(crate) fn coverage(&self) -> (u64, Option<std::ops::Range<u64>>) {
        let (finalized, unresolved, _) = self.state.coverage();
        (finalized, unresolved)
    }

    #[cfg(test)]
    fn take_failure(&self) -> Option<Arc<TakeFailure>> {
        self.state.take_failure()
    }

    /// The take's completion at commit: the accurate pass over the rest of
    /// the take, then the whole text. `None` for a take with no runtime.
    pub(crate) fn finalization(&self) -> Option<self::finalization::TakeFinalization> {
        let pipeline = self.final_pipeline.as_ref()?;
        let committed_samples = TakeState::lock(&self.state.buffer).end();
        let accepted = TakeState::lock(&self.whole_window).accepted_hypotheses(committed_samples);
        Some(pipeline.finalization(committed_samples, accepted))
    }
}

/// Whether `text` ends in sentence-final punctuation.
fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['.', '?', '!'])
}

use crate::engine::EnginePolicy;
/// Silence an interim window keeps after the last speech, 100 ms: long
/// enough for whisper to end a sentence with its punctuation.
pub(crate) const SPEECH_TAIL_SAMPLES: u64 = (EnginePolicy::SAMPLE_RATE / 10) as u64;

/// The audio an interim pass reads, with where it starts and ends and where
/// its open stretch starts, in samples from the take start.
#[derive(Debug)]
pub(crate) struct InterimAudioWindow {
    pub(crate) samples: RetainedPcm,
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) segment_start: u64,
}

impl Take {
    /// The open segment's audio up to the earlier of the buffer end and the
    /// speech tail, at most `window_samples` long. Before any speech, or once
    /// the segment starts past the speech tail, the window is empty at the
    /// segment start.
    ///
    /// # Errors
    /// The 30-second limit's error when the copy does not fit in it.
    pub(crate) fn interim_window(
        &self,
        window_samples: usize,
    ) -> Result<InterimAudioWindow, SessionError> {
        let (segment_start, speech_end) = {
            let segmenter = TakeState::lock(&self.state.segmenter);
            (segmenter.consumed(), segmenter.speech_end())
        };
        let tail_end = speech_end.map_or(0, |end| end.saturating_add(SPEECH_TAIL_SAMPLES));
        let buffer = TakeState::lock(&self.state.buffer);
        let end = buffer.end().min(tail_end).max(segment_start);
        let start = segment_start
            .max(end.saturating_sub(u64::try_from(window_samples).unwrap_or(u64::MAX)));
        Ok(InterimAudioWindow {
            samples: buffer.copy_range(start..end)?,
            start,
            end,
            segment_start,
        })
    }
}

/// The count of final outcomes applied to the take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FinalizedRange {
    pub(crate) seq: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterimSnapshot {
    transcript: String,
    finalized: String,
    agreed: String,
    tentative: String,
}

impl InterimSnapshot {
    /// A snapshot of the three parts, for the wire's tests.
    #[cfg(test)]
    pub(crate) fn from_parts(finalized: String, agreed: String, tentative: String) -> Self {
        Self::new(finalized, agreed, tentative)
    }

    pub(crate) fn new(finalized: String, agreed: String, tentative: String) -> Self {
        let transcript = format!("{finalized}{agreed}{tentative}");
        Self {
            transcript,
            finalized,
            agreed,
            tentative,
        }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.transcript.is_empty()
    }

    pub(crate) fn into_parts(self) -> (String, String, String, String) {
        (self.transcript, self.finalized, self.agreed, self.tentative)
    }
}

use std::ops::Range;

#[derive(Clone, Debug, Eq, PartialEq)]
struct PendingForcedSnapshot {
    text: String,
    range: Range<u64>,
}

/// Displayed words a natural final left after its last word, of which those
/// ending by byte `agreed_end` were shown agreed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AnchoredSuffix {
    text: String,
    agreed_end: usize,
}

impl AnchoredSuffix {
    pub(crate) const fn new(text: String, agreed_end: usize) -> Self {
        Self { text, agreed_end }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) const fn agreed_end(&self) -> usize {
        self.agreed_end
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LivePrefixSnapshot {
    finalized: String,
    finalized_samples: u64,
    /// End of the latest range settled with text; skipped ranges settled
    /// without text can carry `finalized_samples` past it.
    transcribed_samples: u64,
    applied_outcomes: u64,
    pending_forced: Option<PendingForcedSnapshot>,
    anchored: Option<AnchoredSuffix>,
}

impl LivePrefixSnapshot {
    pub(crate) fn new(
        finalized: String,
        finalized_samples: u64,
        transcribed_samples: u64,
        applied_outcomes: u64,
        pending_forced: Option<(String, Range<u64>)>,
        anchored: Option<AnchoredSuffix>,
    ) -> Self {
        Self {
            finalized,
            finalized_samples,
            transcribed_samples,
            applied_outcomes,
            pending_forced: pending_forced
                .map(|(text, range)| PendingForcedSnapshot { text, range }),
            anchored,
        }
    }

    pub(crate) fn finalized(&self) -> &str {
        &self.finalized
    }

    pub(crate) const fn finalized_range(&self) -> FinalizedRange {
        FinalizedRange {
            seq: self.applied_outcomes,
        }
    }

    /// Displayed words the latest natural final left after its last word.
    pub(crate) const fn anchored(&self) -> Option<&AnchoredSuffix> {
        self.anchored.as_ref()
    }

    #[cfg(test)]
    pub(crate) const fn finalized_samples(&self) -> u64 {
        self.finalized_samples
    }

    pub(crate) fn pending_forced(&self) -> Option<(&str, Range<u64>)> {
        self.pending_forced
            .as_ref()
            .map(|pending| (pending.text.as_str(), pending.range.clone()))
    }

    pub(crate) fn coverage_end(&self) -> u64 {
        self.pending_forced
            .as_ref()
            .map_or(self.finalized_samples, |pending| pending.range.end)
    }

    /// End of the audio whose words the live prefix shows, as settled text
    /// or as pending forced text.
    pub(crate) fn text_end(&self) -> u64 {
        self.pending_forced
            .as_ref()
            .map_or(self.transcribed_samples, |pending| pending.range.end)
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        finalized: &str,
        finalized_samples: u64,
        pending_forced: Option<(&str, Range<u64>)>,
    ) -> Self {
        Self::new(
            finalized.to_owned(),
            finalized_samples,
            finalized_samples,
            0,
            pending_forced.map(|(text, range)| (text.to_owned(), range)),
            None,
        )
    }
}

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

const MAX_RETAINED_SECONDS: usize = 30;
const MAX_RETAINED_SAMPLES: usize = EnginePolicy::SAMPLE_RATE * MAX_RETAINED_SECONDS;
const SAMPLES_PER_MS: usize = EnginePolicy::SAMPLE_RATE / 1_000;

/// The error for a request of `requested_samples` against a budget already
/// holding `retained_samples`, in milliseconds so it reads the same as the
/// input buffer's. A partial millisecond of the request counts as a whole
/// one.
fn buffer_too_long(retained_samples: usize, requested_samples: usize) -> SessionError {
    SessionError::BufferTooLong {
        maximum_seconds: MAX_RETAINED_SECONDS,
        retained_ms: retained_samples / SAMPLES_PER_MS,
        requested_ms: requested_samples.div_ceil(SAMPLES_PER_MS),
    }
}

#[derive(Debug, Default)]
struct BudgetState {
    retained: AtomicUsize,
    limit: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct RetainedPcmBudget {
    state: Arc<BudgetState>,
}

impl Default for RetainedPcmBudget {
    fn default() -> Self {
        Self::with_limit(MAX_RETAINED_SAMPLES)
    }
}

impl RetainedPcmBudget {
    pub(crate) fn with_limit(limit: usize) -> Self {
        Self {
            state: Arc::new(BudgetState {
                retained: AtomicUsize::new(0),
                limit,
            }),
        }
    }

    fn reserve(&self, capacity: usize) -> Result<RetainedPcmOwner, SessionError> {
        self.state
            .retained
            .try_update(Ordering::AcqRel, Ordering::Acquire, |retained| {
                retained
                    .checked_add(capacity)
                    .filter(|total| *total <= self.state.limit)
            })
            .map_err(|retained| buffer_too_long(retained, capacity))?;
        Ok(RetainedPcmOwner {
            budget: self.clone(),
            capacity,
        })
    }

    fn reserve_remaining(&self) -> RetainedPcmOwner {
        let mut retained = self.state.retained.load(Ordering::Acquire);
        loop {
            let remaining = self.state.limit.saturating_sub(retained);
            match self.state.retained.compare_exchange_weak(
                retained,
                self.state.limit,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return RetainedPcmOwner {
                        budget: self.clone(),
                        capacity: remaining,
                    };
                }
                Err(actual) => retained = actual,
            }
        }
    }

    fn retained_samples(&self) -> usize {
        self.state.retained.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
pub(crate) struct RetainedPcmOwner {
    budget: RetainedPcmBudget,
    capacity: usize,
}

impl RetainedPcmOwner {
    fn absorb(&mut self, mut other: Self) {
        self.capacity += other.capacity;
        other.capacity = 0;
    }

    fn take_all(&mut self) -> Self {
        let capacity = std::mem::take(&mut self.capacity);
        Self {
            budget: self.budget.clone(),
            capacity,
        }
    }

    fn split_off(&mut self, capacity: usize) -> Self {
        self.capacity -= capacity;
        Self {
            budget: self.budget.clone(),
            capacity,
        }
    }

    fn release(&mut self, capacity: usize) {
        self.capacity -= capacity;
        self.budget
            .state
            .retained
            .fetch_sub(capacity, Ordering::AcqRel);
    }

    #[cfg(test)]
    fn samples(&self) -> usize {
        self.capacity
    }
}

impl Drop for RetainedPcmOwner {
    fn drop(&mut self) {
        self.budget
            .state
            .retained
            .fetch_sub(self.capacity, Ordering::AcqRel);
    }
}

#[derive(Debug)]
pub(crate) struct RetainedPcm {
    samples: Vec<f32>,
    owner: RetainedPcmOwner,
}

impl RetainedPcm {
    pub(crate) fn len(&self) -> usize {
        self.samples.len()
    }

    pub(crate) fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub(crate) fn into_decode(self) -> (Vec<f32>, RetainedPcmOwner) {
        (self.samples, self.owner)
    }

    pub(crate) fn retain_tail(
        mut samples: Vec<f32>,
        owner: RetainedPcmOwner,
        retained_samples: usize,
    ) -> Self {
        let released = samples.len() - retained_samples;
        samples.drain(..released);
        Self { samples, owner }
    }
}

#[derive(Debug)]
pub(crate) struct RollingPcm {
    origin: u64,
    samples: Vec<f32>,
    owner: RetainedPcmOwner,
}

impl RollingPcm {
    pub(crate) fn new(budget: RetainedPcmBudget) -> Self {
        let owner = RetainedPcmOwner {
            budget,
            capacity: 0,
        };
        Self {
            origin: 0,
            samples: Vec::new(),
            owner,
        }
    }

    #[cfg(test)]
    pub(crate) fn append(&mut self, samples: Vec<f32>) -> Result<(), SessionError> {
        self.try_append(samples).map_err(|(error, _)| error)
    }

    /// Appends `samples`, handing them back with the error when the cap
    /// rejects them.
    ///
    /// The cap counts each allocation once. The batch's own capacity is
    /// reserved only when it becomes the buffer, because otherwise it is
    /// copied in and dropped within this call. The copy reserves the
    /// destination's growth alone, and spare capacity the buffer already
    /// holds is already counted.
    pub(crate) fn try_append(&mut self, samples: Vec<f32>) -> Result<(), (SessionError, Vec<f32>)> {
        let retained = self.owner.budget.retained_samples();
        let requested = samples.len();
        let too_long = || buffer_too_long(retained, requested);
        let Some(next_len) = self
            .samples
            .len()
            .checked_add(samples.len())
            .filter(|length| {
                u64::try_from(*length)
                    .ok()
                    .and_then(|length| self.origin.checked_add(length))
                    .is_some()
            })
        else {
            return Err((too_long(), samples));
        };

        if samples.is_empty() {
            return Ok(());
        }
        if self.samples.is_empty() && self.samples.capacity() == 0 {
            return match self.owner.budget.reserve(samples.capacity()) {
                Ok(incoming) => {
                    self.samples = samples;
                    self.owner.absorb(incoming);
                    Ok(())
                }
                Err(error) => Err((error, samples)),
            };
        }

        let old_capacity = self.samples.capacity();
        if next_len > old_capacity {
            let mut headroom = self.owner.budget.reserve_remaining();
            let required = next_len - old_capacity;
            if required > headroom.capacity || self.samples.try_reserve_exact(required).is_err() {
                return Err((too_long(), samples));
            }
            if self.samples.capacity() - old_capacity > headroom.capacity {
                self.samples.shrink_to(next_len);
            }
            let allocated = self.samples.capacity() - old_capacity;
            if allocated > headroom.capacity {
                return Err((too_long(), samples));
            }
            headroom.release(headroom.capacity - allocated);
            self.owner.absorb(headroom);
        }
        self.samples.extend(samples);
        Ok(())
    }

    pub(crate) const fn origin(&self) -> u64 {
        self.origin
    }

    pub(crate) fn end(&self) -> u64 {
        // The length always fits, and appends keep the end within u64.
        let length = u64::try_from(self.samples.len()).unwrap_or(u64::MAX);
        self.origin.saturating_add(length)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.samples.len()
    }

    pub(crate) fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub(crate) fn copy_range(&self, range: Range<u64>) -> Result<RetainedPcm, SessionError> {
        let retained = self.owner.budget.retained_samples();
        // Callers copy only kept audio; a range outside it is refused as
        // too long rather than read.
        let Ok(local) = self.try_local_range(&range) else {
            let requested = range.end.saturating_sub(range.start);
            return Err(buffer_too_long(
                retained,
                usize::try_from(requested).unwrap_or(usize::MAX),
            ));
        };
        let too_long = || buffer_too_long(retained, local.len());
        let mut owner = self.owner.budget.reserve_remaining();
        if local.len() > owner.capacity {
            return Err(too_long());
        }
        let mut samples = Vec::new();
        if samples.try_reserve_exact(local.len()).is_err() || samples.capacity() > owner.capacity {
            return Err(too_long());
        }
        owner.release(owner.capacity - samples.capacity());
        samples.extend_from_slice(&self.samples[local]);
        Ok(RetainedPcm { samples, owner })
    }

    /// Moves `range` out for decoding. The decode normally keeps the resident
    /// allocation and the audio after the range is copied, because a forced
    /// decode returns its overlap into that allocation's spare capacity. When
    /// the cap cannot hold that copy, the range is copied out instead and the
    /// audio after it stays in place (shrinking the resident allocation to
    /// share its already-reserved budget when no spare headroom remains).
    pub(crate) fn transfer_range(
        &mut self,
        range: Range<u64>,
    ) -> Result<RetainedPcm, PcmRangeError> {
        let local = self.try_local_range(&range)?;
        let tail = if local.end == self.samples.len() {
            None
        } else {
            let Some(tail) = self.copy_tail(local.end) else {
                if let Ok(copied) = self.copy_range(range.clone()) {
                    self.samples.drain(..local.end);
                    self.origin = range.end;
                    return Ok(copied);
                }
                return self.split_in_place(local, range.end);
            };
            self.samples.truncate(local.end);
            Some(tail)
        };
        self.samples.drain(..local.start);
        let samples = std::mem::take(&mut self.samples);
        let transferred = self.owner.take_all();
        if let Some((tail, tail_owner)) = tail {
            self.samples = tail;
            self.owner.absorb(tail_owner);
        }
        self.origin = range.end;
        Ok(RetainedPcm {
            samples,
            owner: transferred,
        })
    }

    fn split_in_place(
        &mut self,
        local: Range<usize>,
        end: u64,
    ) -> Result<RetainedPcm, PcmRangeError> {
        let mut range_samples = Vec::new();
        range_samples
            .try_reserve_exact(local.len())
            .map_err(|_| PcmRangeError)?;
        range_samples.extend_from_slice(&self.samples[local.clone()]);
        let tail_len = self.samples.len() - local.end;
        let extra = self.owner.budget.reserve_remaining();
        let available = self.owner.capacity.saturating_add(extra.capacity);
        self.samples.drain(..local.end);
        self.origin = end;
        self.samples.shrink_to_fit();
        if range_samples
            .capacity()
            .checked_add(self.samples.capacity())
            .is_none_or(|total| total > available)
        {
            let mut exact_tail = Vec::new();
            if exact_tail.try_reserve_exact(tail_len).is_err()
                || range_samples
                    .capacity()
                    .checked_add(exact_tail.capacity())
                    .is_none_or(|total| total > available)
            {
                drop(extra);
                return Err(PcmRangeError);
            }
            exact_tail.extend_from_slice(&self.samples);
            self.samples = exact_tail;
        }
        self.owner.absorb(extra);
        let used = range_samples.capacity() + self.samples.capacity();
        self.owner.release(self.owner.capacity - used);
        let transferred = self.owner.split_off(range_samples.capacity());
        Ok(RetainedPcm {
            samples: range_samples,
            owner: transferred,
        })
    }

    fn copy_tail(&self, start: usize) -> Option<(Vec<f32>, RetainedPcmOwner)> {
        let tail_capacity = self.samples.len() - start;
        let mut tail_owner = self.owner.budget.reserve_remaining();
        if tail_capacity > tail_owner.capacity {
            return None;
        }
        let mut tail = Vec::new();
        tail.try_reserve_exact(tail_capacity).ok()?;
        if tail.capacity() > tail_owner.capacity {
            return None;
        }
        tail_owner.release(tail_owner.capacity - tail.capacity());
        tail.extend_from_slice(&self.samples[start..]);
        Some((tail, tail_owner))
    }

    /// Drops resident PCM before `end` in place and returns the freed capacity
    /// to the budget. Unlike `transfer_range` it reserves nothing, so it
    /// succeeds when the cap is full.
    pub(crate) fn release_prefix(&mut self, end: u64) -> Result<(), PcmRangeError> {
        let local = self.try_local_range(&(self.origin..end))?;
        self.samples.drain(..local.end);
        self.samples.shrink_to_fit();
        self.origin = end;
        let freed = self.owner.capacity.saturating_sub(self.samples.capacity());
        self.owner.release(freed);
        Ok(())
    }

    pub(crate) fn compact_to(&mut self, end: u64) -> Result<(), PcmRangeError> {
        let local = self.try_local_range(&(self.origin..end))?;
        self.samples.drain(..local.end);
        self.origin = end;
        if self.samples.is_empty() {
            self.samples = Vec::new();
            let released = self.owner.capacity;
            self.owner.release(released);
        }
        Ok(())
    }

    pub(crate) fn restore_prefix(
        &mut self,
        range: Range<u64>,
        mut prefix: RetainedPcm,
    ) -> Result<(), PcmRangeError> {
        let length = range
            .end
            .checked_sub(range.start)
            .and_then(|length| usize::try_from(length).ok())
            .ok_or(PcmRangeError)?;
        if range.end != self.origin || length != prefix.len() {
            return Err(PcmRangeError);
        }
        if prefix.samples.capacity() - prefix.samples.len() >= self.samples.len() {
            prefix.samples.append(&mut self.samples);
            let previous_owner = std::mem::replace(&mut self.owner, prefix.owner);
            self.samples = prefix.samples;
            self.origin = range.start;
            drop(previous_owner);
            return Ok(());
        }
        let needed = prefix
            .samples
            .len()
            .checked_add(self.samples.len())
            .ok_or(PcmRangeError)?;
        let extra = self.owner.budget.reserve_remaining();
        let available = prefix
            .owner
            .capacity
            .saturating_add(self.owner.capacity)
            .saturating_add(extra.capacity);
        let mut combined = Vec::new();
        if needed > available
            || combined.try_reserve_exact(needed).is_err()
            || combined.capacity() > available
        {
            drop(extra);
            return Err(PcmRangeError);
        }
        combined.extend_from_slice(&prefix.samples);
        combined.extend_from_slice(&self.samples);
        drop(prefix.samples);
        self.owner.absorb(prefix.owner);
        self.owner.absorb(extra);
        let unused = self.owner.capacity - combined.capacity();
        self.owner.release(unused);
        self.samples = combined;
        self.origin = range.start;
        Ok(())
    }

    fn try_local_range(&self, range: &Range<u64>) -> Result<Range<usize>, PcmRangeError> {
        if range.start < self.origin || range.start > range.end || range.end > self.end() {
            return Err(PcmRangeError);
        }
        let start = usize::try_from(range.start - self.origin).map_err(|_| PcmRangeError)?;
        let end = usize::try_from(range.end - self.origin).map_err(|_| PcmRangeError)?;
        Ok(start..end)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PcmRangeError;

pub(crate) fn append_transcript(text: &mut String, piece: &str) {
    if piece.is_empty() {
        return;
    }
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(piece);
}

#[cfg(test)]
#[path = "take/detector-tests.rs"]
mod detector_tests;

#[cfg(test)]
#[path = "take-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "take-interim-tests.rs"]
mod interim_tests;

#[cfg(test)]
#[path = "take-pcm-tests.rs"]
mod pcm_tests;
