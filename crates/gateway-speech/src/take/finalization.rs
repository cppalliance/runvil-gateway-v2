//! Final-decode pipeline that sequences closed segments into a take
//! completion: with a final model, each closed stretch is
//! transcribed again in the background, and at commit the rest of the take
//! is, before the whole text is completed. Ported from Vinnie's
//! `stt/api/src/take/finalization.rs`.

use crate::engine::DecodeOutput;
use crate::engine::DecodeRequest;
use crate::engine::SpeechError;
use crate::runtime::Lease;
use crate::segment::ForcedBoundary;
use std::future::Future;
use std::ops::Range;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;
use tokio::sync::oneshot;

use crate::take::state::TakeFailure;
use crate::take::state::TakeState;
use crate::take::window::AcceptedHypothesis;
use crate::take::window::WholeWindowState;

pub(crate) type TakeFinalization =
    Pin<Box<dyn Future<Output = Result<String, Arc<TakeFailure>>> + Send>>;
pub(super) const FINAL_SEGMENT_CAPACITY: usize = 4;

#[derive(Debug)]
pub(super) enum FinalCommand {
    Closed {
        closed: ClosedRange,
        owner: FinalSegmentOwner,
    },
    Complete {
        committed_samples: u64,
        accepted: Vec<AcceptedHypothesis>,
        reply: oneshot::Sender<Result<String, Arc<TakeFailure>>>,
    },
}

#[derive(Debug)]
pub(super) struct FinalPipeline {
    commands: mpsc::Sender<FinalCommand>,
    task: tokio::task::JoinHandle<()>,
    pending_segments: Arc<AtomicUsize>,
}

impl Drop for FinalPipeline {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FinalPipeline {
    #[cfg(test)]
    pub(super) fn pending_segments(&self) -> usize {
        self.pending_segments.load(Ordering::Acquire)
    }

    pub(super) fn finalization(
        &self,
        committed_samples: u64,
        accepted: Vec<AcceptedHypothesis>,
    ) -> TakeFinalization {
        let commands = self.commands.clone();
        Box::pin(async move {
            let (reply, reply_rx) = oneshot::channel();
            if commands
                .send(FinalCommand::Complete {
                    committed_samples,
                    accepted,
                    reply,
                })
                .await
                .is_err()
            {
                return Err(Arc::new(TakeFailure::PipelineExited));
            }
            reply_rx
                .await
                .unwrap_or_else(|_| Err(Arc::new(TakeFailure::PipelineExited)))
        })
    }
}

#[derive(Debug)]
pub(super) struct FinalSegmentOwner {
    pending_segments: Arc<AtomicUsize>,
}

impl FinalSegmentOwner {
    pub(super) fn reserve(pending_segments: &Arc<AtomicUsize>) -> Option<Self> {
        pending_segments
            .try_update(Ordering::AcqRel, Ordering::Acquire, |pending| {
                (pending < FINAL_SEGMENT_CAPACITY).then_some(pending + 1)
            })
            .ok()?;
        Some(Self {
            pending_segments: Arc::clone(pending_segments),
        })
    }
}

impl Drop for FinalSegmentOwner {
    fn drop(&mut self) {
        self.pending_segments.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) fn spawn_final_pipeline(
    engine: Lease,
    guidance: Arc<[String]>,
    state: Arc<TakeState>,
    whole_window: Arc<Mutex<WholeWindowState>>,
    notify: Option<Arc<tokio::sync::Notify>>,
) -> FinalPipeline {
    let (commands, receiver) = mpsc::channel(FINAL_SEGMENT_CAPACITY);
    let pending_segments = Arc::new(AtomicUsize::new(0));
    let task = tokio::spawn(run_final_pipeline_notifying(
        receiver,
        guidance,
        state,
        whole_window,
        notify,
        move |request| {
            let engine = engine.clone();
            async move { engine.decode(request).await.map(DecodeOutput::into_text) }
        },
    ));
    FinalPipeline {
        commands,
        task,
        pending_segments,
    }
}

#[cfg(test)]
pub(super) async fn run_final_pipeline<D, F>(
    receiver: mpsc::Receiver<FinalCommand>,
    guidance: Arc<[String]>,
    state: Arc<TakeState>,
    whole_window: Arc<Mutex<WholeWindowState>>,
    decode: D,
) where
    D: FnMut(DecodeRequest) -> F,
    F: Future<Output = Result<String, SpeechError>>,
{
    run_final_pipeline_notifying(receiver, guidance, state, whole_window, None, decode).await;
}

async fn run_final_pipeline_notifying<D, F>(
    mut receiver: mpsc::Receiver<FinalCommand>,
    guidance: Arc<[String]>,
    state: Arc<TakeState>,
    whole_window: Arc<Mutex<WholeWindowState>>,
    notify: Option<Arc<tokio::sync::Notify>>,
    mut decode: D,
) where
    D: FnMut(DecodeRequest) -> F,
    F: Future<Output = Result<String, SpeechError>>,
{
    while let Some(command) = receiver.recv().await {
        match command {
            FinalCommand::Closed { closed, owner } => {
                let resident =
                    process_closed(&state, &whole_window, &guidance, &mut decode, closed).await;
                drop(owner);
                if let Some(notify) = &notify {
                    notify.notify_one();
                }
                if !resident {
                    return;
                }
            }
            FinalCommand::Complete {
                committed_samples,
                accepted,
                reply,
            } => {
                let held = std::mem::take(&mut *TakeState::lock(&state.held));
                for closed in held {
                    if !process_closed(&state, &whole_window, &guidance, &mut decode, closed).await
                    {
                        return;
                    }
                }
                let (start, forced) = {
                    let segmenter = TakeState::lock(&state.segmenter);
                    (
                        segmenter.consumed(),
                        segmenter.terminal_boundary(committed_samples),
                    )
                };
                let range = forced
                    .as_ref()
                    .map_or(start..committed_samples, ForcedBoundary::decode_range);
                let transferred = TakeState::lock(&state.buffer).transfer_range(range.clone());
                let Ok(tail) = transferred else {
                    state.record_failure(TakeFailure::FinalTailEvicted);
                    drop(reply.send(state.completion(&accepted, committed_samples)));
                    break;
                };
                process_samples(
                    &state,
                    &whole_window,
                    &guidance,
                    &mut decode,
                    tail,
                    range,
                    forced,
                )
                .await;
                drop(reply.send(state.completion(&accepted, committed_samples)));
                break;
            }
        }
    }
}

/// Decodes or settles one closed range, and says whether its audio was
/// still held. Ranges arrive in audio order, so it always is; were it not,
/// the pipeline ends (as Vinnie's panic did), which the take then reports
/// as [`TakeFailure::PipelineExited`].
async fn process_closed<D, F>(
    state: &Arc<TakeState>,
    whole_window: &Mutex<WholeWindowState>,
    guidance: &[String],
    decode: &mut D,
    closed: ClosedRange,
) -> bool
where
    D: FnMut(DecodeRequest) -> F,
    F: Future<Output = Result<String, SpeechError>>,
{
    match closed {
        ClosedRange::Segment {
            range,
            forced,
            leading_silence,
            ..
        } => {
            record_leading_silence(state, whole_window, leading_silence);
            let transferred = TakeState::lock(&state.buffer).transfer_range(range.clone());
            let Ok(samples) = transferred else {
                return not_resident(&range);
            };
            process_samples(
                state,
                whole_window,
                guidance,
                decode,
                samples,
                range,
                forced,
            )
            .await;
        }
        ClosedRange::Skipped {
            range,
            reason,
            leading_silence,
            silent_through,
        } => {
            record_leading_silence(state, whole_window, leading_silence);
            if TakeState::lock(&state.buffer)
                .compact_to(range.end)
                .is_err()
            {
                return not_resident(&range);
            }
            record_clipped(
                state,
                whole_window,
                FinalRangeOutcome::skipped(range, reason),
                silent_through,
            );
        }
        ClosedRange::Released {
            range,
            leading_silence,
            text_through,
        } => {
            record_leading_silence(state, whole_window, leading_silence);
            record_clipped(
                state,
                whole_window,
                FinalRangeOutcome::skipped(range, SkipReason::Released),
                text_through,
            );
        }
    }
    true
}

/// Logs a closed range whose audio is no longer held, which ends the
/// pipeline.
fn not_resident(range: &Range<u64>) -> bool {
    tracing::error!(
        start = range.start,
        end = range.end,
        "a closed speech range was no longer held; the take's accurate passes end"
    );
    false
}

fn record_leading_silence(
    state: &TakeState,
    whole_window: &Mutex<WholeWindowState>,
    range: Option<Range<u64>>,
) {
    if let Some(range) = range {
        record_outcome(
            state,
            whole_window,
            FinalRangeOutcome::skipped(range, SkipReason::Silence),
        );
    }
}

pub(super) fn record_outcome(
    state: &TakeState,
    whole_window: &Mutex<WholeWindowState>,
    outcome: FinalRangeOutcome,
) {
    let window = TakeState::lock(whole_window);
    let accepted = window.accepted_hypotheses(outcome.range.end);
    let shown = window.shown();
    drop(window);
    state.record_final_outcome(outcome, &accepted, &shown);
}

/// Records a range that settles from accepted text without a final decode: a
/// skipped click or a range the PCM cap released. Accepted text whose window
/// ran on past the range end through `text_through` counts as ending with the
/// range and can stand in for it.
fn record_clipped(
    state: &TakeState,
    whole_window: &Mutex<WholeWindowState>,
    outcome: FinalRangeOutcome,
    text_through: u64,
) {
    let end = outcome.range.end;
    let window = TakeState::lock(whole_window);
    let accepted = window
        .accepted_hypotheses(text_through.max(end))
        .into_iter()
        .map(|hypothesis| {
            let range = hypothesis.range();
            if range.start < end && range.end > end {
                AcceptedHypothesis::new(range.start..end, hypothesis.text().to_owned())
            } else {
                hypothesis
            }
        })
        .collect::<Vec<_>>();
    let shown = window.shown();
    drop(window);
    state.record_final_outcome(outcome, &accepted, &shown);
}

use std::collections::VecDeque;

use tokio::sync::mpsc::error::TrySendError;

use crate::audio::SessionError;

use crate::segment::SegmentOutcome;

use crate::take::RollingPcm;

/// A closed range on its way to the final pass.
#[derive(Debug)]
pub(in crate::take) enum ClosedRange {
    Segment {
        range: Range<u64>,
        forced: Option<ForcedBoundary>,
        leading_silence: Option<Range<u64>>,
        /// End of the silence the segmenter heard after `range` before it
        /// closed the segment, or the end of `range` when a stride cut it.
        silent_through: u64,
    },
    Skipped {
        range: Range<u64>,
        reason: SkipReason,
        leading_silence: Option<Range<u64>>,
        /// End of the silence the segmenter heard after `range` before it
        /// closed the segment.
        silent_through: u64,
    },
    /// Released under the PCM cap before a queue slot opened; its PCM is
    /// gone and its accepted interim text is final.
    Released {
        range: Range<u64>,
        leading_silence: Option<Range<u64>>,
        /// End of the accepted windows that may stand in for `range`.
        text_through: u64,
    },
}

impl ClosedRange {
    fn closed(outcome: SegmentOutcome, previous_consumed: u64, scanned: u64) -> Self {
        let range = match &outcome {
            SegmentOutcome::Decode(range) | SegmentOutcome::Skipped(range) => range.clone(),
            SegmentOutcome::Forced(boundary) => boundary.decode_range(),
        };
        let leading_silence =
            (previous_consumed < range.start).then_some(previous_consumed..range.start);
        match outcome {
            SegmentOutcome::Decode(_) => Self::Segment {
                range,
                forced: None,
                leading_silence,
                silent_through: scanned,
            },
            SegmentOutcome::Forced(boundary) => Self::Segment {
                // A stride may cut behind the scan, where speech resumed.
                silent_through: if boundary.retains_overlap() {
                    range.end
                } else {
                    scanned
                },
                range,
                forced: Some(boundary),
                leading_silence,
            },
            SegmentOutcome::Skipped(_) => Self::Skipped {
                range,
                reason: SkipReason::BelowSpeechThreshold,
                leading_silence,
                silent_through: scanned,
            },
        }
    }

    /// Whether releasing frees this range's PCM now: every earlier range must
    /// have left the buffer.
    fn releasable(&self, origin: u64) -> bool {
        match self {
            Self::Segment {
                range,
                leading_silence,
                ..
            }
            | Self::Skipped {
                range,
                leading_silence,
                ..
            } => {
                origin
                    >= leading_silence
                        .as_ref()
                        .map_or(range.start, |silence| silence.start)
            }
            Self::Released { .. } => false,
        }
    }

    fn range(&self) -> Range<u64> {
        let (Self::Segment { range, .. }
        | Self::Skipped { range, .. }
        | Self::Released { range, .. }) = self;
        range.clone()
    }

    /// A released forced window keeps only its new audio, because its
    /// predecessor's final text covers the overlap. Accepted text running
    /// past a silence close ran on only into that silence, and past a stride
    /// cut into audio the successor decodes, so either stands in for the
    /// released range.
    fn release(&mut self) {
        let (range, text_through) = match self {
            Self::Segment {
                forced: Some(boundary),
                silent_through,
                ..
            } => (
                boundary.new_audio(),
                if boundary.retains_overlap() {
                    u64::MAX
                } else {
                    *silent_through
                },
            ),
            Self::Segment {
                range,
                silent_through,
                ..
            }
            | Self::Skipped {
                range,
                silent_through,
                ..
            } => (range.clone(), *silent_through),
            Self::Released {
                range,
                text_through,
                ..
            } => (range.clone(), *text_through),
        };
        let (Self::Segment {
            leading_silence, ..
        }
        | Self::Skipped {
            leading_silence, ..
        }
        | Self::Released {
            leading_silence, ..
        }) = self;
        let released = Self::Released {
            range,
            leading_silence: leading_silence.take(),
            text_through,
        };
        *self = released;
    }

    /// Detaches a forced successor of the released stride that ended at `end`.
    fn detach_from(&mut self, end: u64) {
        let Self::Segment { range, forced, .. } = self else {
            return;
        };
        let Some(boundary) = forced
            .as_ref()
            .filter(|boundary| boundary.overlap().is_some_and(|overlap| overlap.end == end))
        else {
            return;
        };
        let new_audio = boundary.new_audio();
        let stride = boundary.retains_overlap();
        *forced = stride.then(|| ForcedBoundary::first(new_audio.clone()));
        *range = new_audio;
    }
}

enum Submission {
    Queued,
    Full(ClosedRange),
    Exited,
}

impl FinalPipeline {
    /// Queues held ranges in audio order while the queue has room, then each
    /// newly closed range, holding it behind any range still waiting.
    pub(in crate::take) fn submit_closed_segments(&self, state: &TakeState) {
        let mut held = TakeState::lock(&state.held);
        while let Some(closed) = held.pop_front() {
            match self.try_submit(closed) {
                Submission::Queued => {}
                Submission::Full(closed) => {
                    held.push_front(closed);
                    break;
                }
                Submission::Exited => {
                    state.record_failure(TakeFailure::PipelineExited);
                    return;
                }
            }
        }
        while let Some(closed) = poll_closed(state) {
            if !held.is_empty() {
                held.push_back(closed);
                continue;
            }
            match self.try_submit(closed) {
                Submission::Queued => {}
                Submission::Full(closed) => held.push_back(closed),
                Submission::Exited => {
                    state.record_failure(TakeFailure::PipelineExited);
                    return;
                }
            }
        }
    }

    fn try_submit(&self, closed: ClosedRange) -> Submission {
        let Some(owner) = FinalSegmentOwner::reserve(&self.pending_segments) else {
            return Submission::Full(closed);
        };
        match self.commands.try_reserve() {
            Ok(permit) => {
                permit.send(FinalCommand::Closed { closed, owner });
                Submission::Queued
            }
            Err(TrySendError::Full(())) => Submission::Full(closed),
            Err(TrySendError::Closed(())) => Submission::Exited,
        }
    }
}

fn poll_closed(state: &TakeState) -> Option<ClosedRange> {
    let mut segmenter = TakeState::lock(&state.segmenter);
    let previous_consumed = segmenter.consumed();
    let outcome = segmenter.poll()?;
    Some(ClosedRange::closed(
        outcome,
        previous_consumed,
        segmenter.scanned(),
    ))
}

/// Appends `samples`, releasing the oldest held range each time the retained
/// PCM cap would otherwise reject them.
pub(in crate::take) fn append_releasing(
    state: &TakeState,
    mut samples: Vec<f32>,
) -> Result<(), SessionError> {
    let mut held = TakeState::lock(&state.held);
    let mut buffer = TakeState::lock(&state.buffer);
    loop {
        match buffer.try_append(samples) {
            Ok(()) => return Ok(()),
            Err((_, rejected)) if release_oldest(state, &mut held, &mut buffer) => {
                samples = rejected;
            }
            Err((error, _)) => return Err(error),
        }
    }
}

fn releasable_index(held: &VecDeque<ClosedRange>, origin: u64) -> Option<usize> {
    held.iter()
        .position(|closed| !matches!(closed, ClosedRange::Released { .. }))
        .filter(|index| held[*index].releasable(origin))
}

fn release_oldest(
    state: &TakeState,
    held: &mut VecDeque<ClosedRange>,
    buffer: &mut RollingPcm,
) -> bool {
    let Some(index) = releasable_index(held, buffer.origin()) else {
        return false;
    };
    let end = held[index].range().end;
    if buffer.release_prefix(end).is_err() {
        return false;
    }
    held[index].release();
    match held.get_mut(index + 1) {
        Some(next) => next.detach_from(end),
        None => TakeState::lock(&state.segmenter).forget_forced_predecessor(end),
    }
    true
}

use crate::engine::DecodeMode;

use crate::engine::EnginePolicy;

use crate::segment::FORCED_OVERLAP_SAMPLES;

use crate::take::RetainedPcm;

pub(super) async fn process_samples<D, F>(
    state: &Arc<TakeState>,
    whole_window: &Mutex<WholeWindowState>,
    guidance: &[String],
    decode: &mut D,
    samples: RetainedPcm,
    range: Range<u64>,
    forced: Option<ForcedBoundary>,
) where
    D: FnMut(DecodeRequest) -> F,
    F: Future<Output = Result<String, SpeechError>>,
{
    if state.has_failure() {
        return;
    }
    let skipped = if samples.len() < EnginePolicy::MIN_WINDOW_SAMPLES {
        Some(SkipReason::BelowFinalWindow)
    } else if !heard_speech(state, &range) {
        Some(SkipReason::NoSpeech)
    } else if EnginePolicy::is_silence(samples.samples()) {
        Some(SkipReason::Silence)
    } else {
        None
    };
    if let Some(reason) = skipped {
        if forced.is_some() {
            state.record_failure(TakeFailure::ForcedWindowNotDecodable);
        } else {
            self::record_outcome(
                state,
                whole_window,
                FinalRangeOutcome::skipped(range, reason),
            );
        }
        return;
    }

    match forced {
        Some(boundary) => {
            process_forced(state, whole_window, guidance, decode, samples, boundary).await;
        }
        None => {
            process_natural(state, whole_window, guidance, decode, samples, range).await;
        }
    }
}

/// Whether the take's detector heard speech in `range`. Every final range
/// either holds the speech run it closed on or runs to the buffer end, so
/// speech ending after its start lies within it.
fn heard_speech(state: &TakeState, range: &Range<u64>) -> bool {
    TakeState::lock(&state.segmenter)
        .speech_end()
        .is_some_and(|end| end > range.start)
}

async fn process_natural<D, F>(
    state: &TakeState,
    whole_window: &Mutex<WholeWindowState>,
    guidance: &[String],
    decode: &mut D,
    samples: RetainedPcm,
    range: Range<u64>,
) where
    D: FnMut(DecodeRequest) -> F,
    F: Future<Output = Result<String, SpeechError>>,
{
    let finalized = state.decoded_text();
    let (samples, owner) = samples.into_decode();
    let request = DecodeRequest::new(DecodeMode::Final, samples, guidance.to_vec(), finalized)
        .with_lifetime_guard(owner);
    record_decode(state, whole_window, decode(request).await, |text| {
        FinalRangeOutcome::decoded(range, text)
    });
}

async fn process_forced<D, F>(
    state: &Arc<TakeState>,
    whole_window: &Mutex<WholeWindowState>,
    guidance: &[String],
    decode: &mut D,
    samples: RetainedPcm,
    boundary: ForcedBoundary,
) where
    D: FnMut(DecodeRequest) -> F,
    F: Future<Output = Result<String, SpeechError>>,
{
    let finalized = state.decoded_text();
    let (samples, owner) = samples.into_decode();
    let (returned, receiver) = oneshot::channel();
    let retirement_state = Arc::clone(state);
    let retirement_boundary = boundary.clone();
    let request = DecodeRequest::new(DecodeMode::Final, samples, guidance.to_vec(), finalized)
        .with_sample_retirement(move |samples| {
            let restored = if retirement_boundary.retains_overlap() {
                restore_overlap(&retirement_state, &retirement_boundary, samples, owner)
            } else {
                drop(samples);
                drop(owner);
                true
            };
            let _ = returned.send(restored);
        });
    let outcome = decode(request).await;
    let Ok(restored) = receiver.await else {
        state.record_failure(TakeFailure::RetirementFailed);
        return;
    };
    if !restored {
        state.record_failure(TakeFailure::OwnershipInconsistent);
        return;
    }
    record_decode(state, whole_window, outcome, |text| {
        FinalRangeOutcome::forced(boundary, text)
    });
}

fn restore_overlap(
    state: &TakeState,
    boundary: &ForcedBoundary,
    samples: Vec<f32>,
    owner: crate::take::RetainedPcmOwner,
) -> bool {
    let new_audio = boundary.new_audio();
    let Some(start) = new_audio.end.checked_sub(FORCED_OVERLAP_SAMPLES as u64) else {
        return false;
    };
    let range = start..new_audio.end;
    let mut buffer = TakeState::lock(&state.buffer);
    if buffer.origin() > range.end {
        return true;
    }
    let overlap = RetainedPcm::retain_tail(samples, owner, FORCED_OVERLAP_SAMPLES);
    buffer.origin() == range.end && buffer.restore_prefix(range, overlap).is_ok()
}

fn record_decode(
    state: &TakeState,
    whole_window: &Mutex<WholeWindowState>,
    outcome: Result<String, SpeechError>,
    completed: impl FnOnce(String) -> FinalRangeOutcome,
) {
    match outcome {
        Ok(text) => self::record_outcome(state, whole_window, completed(text)),
        Err(error) => state.record_failure(TakeFailure::Speech(error)),
    }
}

use crate::take::append_transcript;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SkipReason {
    BelowSpeechThreshold,
    BelowFinalWindow,
    NoSpeech,
    Silence,
    Released,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum FinalRangeResult {
    Decoded(String),
    Skipped(SkipReason),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum FinalBoundary {
    Natural,
    Forced(ForcedBoundary),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FinalRangeOutcome {
    pub(super) range: Range<u64>,
    pub(super) boundary: FinalBoundary,
    pub(super) result: FinalRangeResult,
}

impl FinalRangeOutcome {
    pub(super) fn decoded(range: Range<u64>, text: String) -> Self {
        Self {
            range,
            boundary: FinalBoundary::Natural,
            result: FinalRangeResult::Decoded(text),
        }
    }

    pub(super) fn forced(boundary: ForcedBoundary, text: String) -> Self {
        Self {
            range: boundary.decode_range(),
            boundary: FinalBoundary::Forced(boundary),
            result: FinalRangeResult::Decoded(text),
        }
    }

    pub(super) fn skipped(range: Range<u64>, reason: SkipReason) -> Self {
        Self {
            range,
            boundary: FinalBoundary::Natural,
            result: FinalRangeResult::Skipped(reason),
        }
    }
}

pub(super) fn assemble_completion(
    outcomes: &[FinalRangeOutcome],
    accepted: &[AcceptedHypothesis],
    committed_samples: u64,
) -> String {
    let mut transcript = String::new();
    let mut used = vec![false; accepted.len()];
    for (outcome_index, outcome) in outcomes.iter().enumerate() {
        match &outcome.result {
            FinalRangeResult::Decoded(text) => append_transcript(&mut transcript, text),
            FinalRangeResult::Skipped(_) => {
                let candidate = accepted.iter().enumerate().find(|(index, hypothesis)| {
                    !used[*index]
                        && hypothesis.range().end <= committed_samples
                        && skipped_outcomes_exactly_cover(
                            outcomes,
                            outcome_index,
                            &hypothesis.range(),
                        )
                });
                if let Some((index, hypothesis)) = candidate {
                    used[index] = true;
                    append_transcript(&mut transcript, hypothesis.text());
                }
            }
        }
    }
    transcript
}

fn skipped_outcomes_exactly_cover(
    outcomes: &[FinalRangeOutcome],
    first: usize,
    hypothesis: &Range<u64>,
) -> bool {
    if outcomes[first].range.start > hypothesis.start
        || outcomes[first].range.end <= hypothesis.start
    {
        return false;
    }
    let mut covered_end = hypothesis.start;
    for outcome in &outcomes[first..] {
        if !matches!(outcome.result, FinalRangeResult::Skipped(_)) {
            return false;
        }
        if outcome.range.end <= covered_end {
            continue;
        }
        if outcome.range.start > covered_end {
            return false;
        }
        covered_end = outcome.range.end;
        if covered_end >= hypothesis.end {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod final_outcome_tests {
    use super::{FinalRangeOutcome, SkipReason, assemble_completion};
    use crate::take::window::AcceptedHypothesis;

    #[test]
    fn s23_7_final_outcomes_and_accepted_text_keep_absolute_ranges() {
        let origin = u64::from(u32::MAX) + 32_000;
        let outcomes = [
            FinalRangeOutcome::decoded(origin..origin + 16_000, "first".to_owned()),
            FinalRangeOutcome::skipped(
                origin + 16_000..origin + 24_000,
                SkipReason::BelowFinalWindow,
            ),
        ];
        let accepted = [AcceptedHypothesis::new(
            origin + 16_000..origin + 24_000,
            "tail".to_owned(),
        )];

        let range: std::ops::Range<u64> = outcomes[1].range.clone();
        assert_eq!(
            assemble_completion(&outcomes, &accepted, origin + 24_000),
            "first tail"
        );
        assert_eq!(range.start, origin + 16_000);
    }
}

#[cfg(test)]
#[path = "finalization/release-tests.rs"]
mod release_tests;

#[cfg(test)]
#[path = "finalization/short-tests.rs"]
mod short_tests;

#[cfg(test)]
#[path = "finalization/speech-tests.rs"]
mod speech_tests;

#[cfg(test)]
#[path = "finalization-tests.rs"]
mod tests;
