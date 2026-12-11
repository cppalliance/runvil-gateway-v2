//! Splitting a take at silences (S-23.7): a stretch of speech closes after
//! 2 seconds of silence, sounds under 250 ms are dropped as clicks, and
//! continuous speech gets a boundary about every 10 seconds whose successor
//! repeats the 8 seconds before it. Ported from Vinnie's
//! `stt/api/src/segment.rs`, with his finer rules (PLAN-32.md D8).
//!
//! [`Segmenter`] classifies a growing take buffer one detector chunk at a
//! time and reports a completed speech segment each time a run of silence
//! long enough to be a segment boundary follows speech. The session hands
//! each reported range to the final-pass worker while the take is still
//! recording, so on `stop` only the unclosed tail remains to transcribe.

use crate::speech::engine::DetectorError;
use crate::speech::engine::EnginePolicy;
use crate::speech::engine::SpeechDetector;
use crate::speech::take::SPEECH_TAIL_SAMPLES;
use std::collections::VecDeque;
use std::ops::Range;

/// Analysis frame length: one detector chunk, 32 ms at 16 kHz.
pub(crate) const FRAME_SAMPLES: usize = EnginePolicy::DETECTOR_CHUNK_SAMPLES;
pub(crate) const FORCED_OVERLAP_SAMPLES: usize = EnginePolicy::SAMPLE_RATE * 8;

/// Speech shorter than 250 ms is discarded as a click or cough rather than
/// transcribed, where whisper would hallucinate a word for it.
const MIN_SPEECH_SAMPLES: usize = EnginePolicy::SAMPLE_RATE / 4;

const _: () = assert!(SHORT_BURST_SAMPLES > MIN_SPEECH_SAMPLES as u64);
// An interim window's speech tail ends inside the closed segment's hangover.
const _: () = assert!(SPEECH_TAIL_SAMPLES <= HANGOVER_SAMPLES);

/// Incremental speech segmenter over one take's PCM buffer.
///
/// The buffer is append-only for the life of a take. Each
/// [`classify`](Segmenter::classify) hands the frames completed since the
/// last call to the take's detector, on one grid from sample 0, and each
/// [`poll`](Segmenter::poll) applies the endpoint rules to the decisions
/// classified since the last poll. Ranges are indices into that buffer.
#[derive(Debug)]
pub(crate) struct Segmenter {
    /// The take's detector, dropped at its first error so that no later
    /// frame is classified.
    detector: Option<Box<dyn SpeechDetector>>,
    /// End of the latest classified frame.
    classified: u64,
    /// The speech runs classified at or after `cursor`, oldest first.
    queued: VecDeque<Range<u64>>,
    /// Next frame the endpoint rules have not decided on.
    cursor: u64,
    /// The tracked speech run and the end of the last completed segment.
    endpoint: EndpointState,
    /// End of the preceding forced stride when uninterrupted speech may
    /// overlap it.
    forced_predecessor: Option<u64>,
    /// Start of the segment whose latest accepted interim text ends a
    /// sentence, if one does.
    sentence_end: Option<u64>,
    /// End of the latest classified frame the detector read as speech.
    speech_end: u64,
}

/// What the detector heard before some sample: where its last speech frame
/// ended, with speech classified after that sample counting as reaching it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpeechBefore {
    speech_end: u64,
}

impl SpeechBefore {
    #[cfg(test)]
    pub(crate) const fn for_test(speech_end: u64) -> Self {
        Self { speech_end }
    }

    /// An upper bound on the speech heard after `since`, past the hangover
    /// that the trailing sound of a word ending at `since` may spill over.
    pub(crate) const fn after(self, since: u64) -> u64 {
        self.speech_end
            .saturating_sub(since.saturating_add(HANGOVER_SAMPLES))
    }
}

impl Segmenter {
    /// A fresh segmenter positioned at the start of a take buffer.
    #[must_use]
    pub(crate) fn new(detector: Box<dyn SpeechDetector>) -> Self {
        Self::from_detector(Some(detector))
    }

    /// A segmenter for a take whose detector never opened: it classifies
    /// nothing.
    #[must_use]
    pub(crate) fn without_detector() -> Self {
        Self::from_detector(None)
    }

    fn from_detector(detector: Option<Box<dyn SpeechDetector>>) -> Self {
        Self {
            detector,
            classified: 0,
            queued: VecDeque::new(),
            cursor: 0,
            endpoint: EndpointState::default(),
            forced_predecessor: None,
            sentence_end: None,
            speech_end: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_consumed_for_test(&mut self, consumed: u64) {
        self.endpoint.consumed = consumed;
    }

    /// Index past which all audio has been segmented; the unprocessed tail
    /// of the take is `buffer[self.consumed()..]`.
    #[must_use]
    pub(crate) fn consumed(&self) -> u64 {
        self.endpoint.consumed
    }

    /// Records whether the latest accepted interim text, decoded from the
    /// segment that starts at `segment_start`, ends a sentence. The hint
    /// shortens the closing silence only while that segment is still open.
    pub(crate) fn set_sentence_end(&mut self, segment_start: u64, ends_sentence: bool) {
        self.sentence_end = ends_sentence.then_some(segment_start);
    }

    /// Whether the open segment's latest accepted interim text ends a sentence.
    pub(crate) fn ends_sentence(&self) -> bool {
        self.sentence_end == Some(self.endpoint.consumed)
    }

    /// The next frame the endpoint rules have not decided on. Right after a
    /// silence rule closes a segment, the audio from the segment's end
    /// through it is silence.
    pub(crate) const fn scanned(&self) -> u64 {
        self.cursor
    }

    /// End of the latest frame the detector read as speech, or `None`
    /// before it has read any.
    pub(crate) fn speech_end(&self) -> Option<u64> {
        (self.speech_end > 0).then_some(self.speech_end)
    }

    /// What the detector heard before `end`, or `None` while a whole frame
    /// before `end` is unclassified.
    pub(crate) fn speech_before(&self, end: u64) -> Option<SpeechBefore> {
        (self.classified.saturating_add(FRAME_SAMPLES as u64) >= end).then(|| SpeechBefore {
            speech_end: self.speech_end.min(end),
        })
    }

    /// Stops the next segment from overlapping the forced stride that ended
    /// at `end`, whose audio was released without a final decode.
    pub(crate) fn forget_forced_predecessor(&mut self, end: u64) {
        if self.forced_predecessor == Some(end) {
            self.forced_predecessor = None;
        }
    }

    pub(crate) fn terminal_boundary(&self, end: u64) -> Option<ForcedBoundary> {
        let consumed = self.endpoint.consumed;
        (consumed < end && self.forced_predecessor == Some(consumed))
            .then(|| Self::successor(consumed..end, false))
    }

    /// Classifies every frame completed since the last call, in order, and
    /// queues the decisions for [`poll`](Self::poll) when `closes_segments`.
    /// A take without a final pipeline never polls, so it queues nothing.
    ///
    /// # Errors
    /// Returns the detector's error on the frame it fails on, once. That
    /// frame and every later one stay unclassified.
    pub(crate) fn classify(
        &mut self,
        buffer: &[f32],
        buffer_origin: u64,
        closes_segments: bool,
    ) -> Result<(), DetectorError> {
        let Some(detector) = self.detector.as_mut() else {
            return Ok(());
        };
        while let Some(frame) = self
            .classified
            .checked_sub(buffer_origin)
            .and_then(|start| usize::try_from(start).ok())
            .and_then(|start| buffer.get(start..start.checked_add(FRAME_SAMPLES)?))
        {
            let speech = match detector.classify(frame) {
                Ok(speech) => speech,
                Err(error) => {
                    self.detector = None;
                    return Err(error);
                }
            };
            let start = self.classified;
            self.classified += FRAME_SAMPLES as u64;
            if !speech {
                continue;
            }
            self.speech_end = self.classified;
            if closes_segments {
                match self.queued.back_mut() {
                    Some(run) if run.end == start => run.end = self.classified,
                    _ => self.queued.push_back(start..self.classified),
                }
            }
        }
        Ok(())
    }

    /// Applies the endpoint rules to the queued decisions and returns the
    /// range of the next completed speech segment, if one closed. Call in a
    /// loop: a large arrival can complete more than one segment.
    pub(crate) fn poll(&mut self) -> Option<SegmentOutcome> {
        loop {
            while self
                .queued
                .front()
                .is_some_and(|run| run.end <= self.cursor)
            {
                self.queued.pop_front();
            }
            let frame_end = self.cursor.saturating_add(FRAME_SAMPLES as u64);
            let silent = (frame_end <= self.classified).then(|| {
                self.queued
                    .front()
                    .is_none_or(|run| run.start > self.cursor)
            });
            let scan = Scan {
                cursor: self.cursor,
                received: self.classified,
                silent,
                sentence_end: self.ends_sentence(),
            };
            let advance = self::endpoint(self.endpoint, scan)?;
            self.cursor = advance.cursor;
            self.endpoint = advance.state;
            if let Some(closed) = advance.closed {
                return Some(self.outcome(closed));
            }
        }
    }

    /// Classifies a closed segment. Overlap ownership and the click rule read
    /// the speech run, so padding never turns a click into a decode, or a
    /// resumed run into a successor of the stride before its pause. Any other
    /// run holds a word, so the final pass decodes it, however short.
    fn outcome(&mut self, closed: Closed) -> SegmentOutcome {
        let Closed {
            rule,
            speech,
            segment,
        } = closed;
        let continues = self.forced_predecessor == Some(speech.start);
        self.forced_predecessor = (rule == Rule::Stride).then_some(segment.end);
        let speech_samples = speech.end - speech.start;
        match rule {
            Rule::Stride if continues => SegmentOutcome::Forced(Self::successor(segment, true)),
            Rule::Stride => SegmentOutcome::Forced(ForcedBoundary::first(segment)),
            Rule::Silence if speech_samples < MIN_SPEECH_SAMPLES as u64 => {
                SegmentOutcome::Skipped(segment)
            }
            Rule::Silence if continues => SegmentOutcome::Forced(Self::successor(segment, false)),
            Rule::Silence => SegmentOutcome::Decode(self.reaching_final_window(segment)),
        }
    }

    /// `segment`, extended into the closing silence already scanned until it
    /// holds the final window, because the final pass skips a shorter window.
    /// Only a run whose pre-roll the take start or a stride cut short needs it.
    fn reaching_final_window(&mut self, segment: Range<u64>) -> Range<u64> {
        let floor = segment
            .start
            .saturating_add(EnginePolicy::MIN_WINDOW_SAMPLES as u64);
        let end = segment.end.max(floor.min(self.cursor));
        self.endpoint.consumed = end;
        segment.start..end
    }

    fn successor(new_audio: Range<u64>, retain_overlap: bool) -> ForcedBoundary {
        // A forced stride is longer than its overlap, so this never saturates.
        let overlap_start = new_audio
            .start
            .saturating_sub(FORCED_OVERLAP_SAMPLES as u64);
        if retain_overlap {
            ForcedBoundary::overlapping(overlap_start..new_audio.start, new_audio)
        } else {
            ForcedBoundary::overlapping_final(overlap_start..new_audio.start, new_audio)
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SegmentOutcome {
    Decode(Range<u64>),
    Forced(ForcedBoundary),
    Skipped(Range<u64>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ForcedBoundary {
    decode_range: Range<u64>,
    new_audio: Range<u64>,
    overlap: Option<Range<u64>>,
    retain_overlap: bool,
}

impl ForcedBoundary {
    pub(crate) fn first(new_audio: Range<u64>) -> Self {
        Self {
            decode_range: new_audio.clone(),
            new_audio,
            overlap: None,
            retain_overlap: true,
        }
    }

    pub(crate) fn overlapping(overlap: Range<u64>, new_audio: Range<u64>) -> Self {
        Self::overlapping_successor(overlap, new_audio, true)
    }

    pub(crate) fn overlapping_final(overlap: Range<u64>, new_audio: Range<u64>) -> Self {
        Self::overlapping_successor(overlap, new_audio, false)
    }

    fn overlapping_successor(
        overlap: Range<u64>,
        new_audio: Range<u64>,
        retain_overlap: bool,
    ) -> Self {
        Self {
            decode_range: overlap.start..new_audio.end,
            new_audio,
            overlap: Some(overlap),
            retain_overlap,
        }
    }

    pub(crate) fn decode_range(&self) -> Range<u64> {
        self.decode_range.clone()
    }

    pub(crate) fn new_audio(&self) -> Range<u64> {
        self.new_audio.clone()
    }

    pub(crate) fn overlap(&self) -> Option<Range<u64>> {
        self.overlap.clone()
    }

    pub(crate) const fn retains_overlap(&self) -> bool {
        self.retain_overlap
    }
}

/// Silence must persist this long after speech to close a segment: 2 s,
/// long enough to survive sentence-internal pauses and natural breathing
/// gaps, short enough that the final pass starts well before the user stops
/// talking.
const MIN_SILENCE_SAMPLES: u64 = (EnginePolicy::SAMPLE_RATE * 2) as u64;

/// Silence that closes a segment whose latest accepted interim text ends in
/// sentence-final punctuation: 0.2 s, so a finished sentence reaches the final
/// pass without waiting out the pause allowance for a sentence still going.
const SENTENCE_END_SILENCE_SAMPLES: u64 = (EnginePolicy::SAMPLE_RATE / 5) as u64;

/// Speech runs shorter than this close after [`SENTENCE_END_SILENCE_SAMPLES`]
/// even without the sentence-end hint: 1 s, so a lone word or a short reply
/// reaches the final pass without waiting out the pause allowance for a
/// sentence still going. A run that continues through a stride is the tail
/// of a longer utterance, so it keeps that allowance however short it is.
pub(crate) const SHORT_BURST_SAMPLES: u64 = EnginePolicy::SAMPLE_RATE as u64;

/// Speech runs this long before a stride closes it: 10 s rounded up to whole
/// frames (313 frames, 10.016 s), so a stride ends on the frame grid and
/// scanning after it stays on that grid.
const FORCED_STRIDE_SAMPLES: u64 =
    ((EnginePolicy::SAMPLE_RATE * 10).div_ceil(FRAME_SAMPLES) * FRAME_SAMPLES) as u64;

/// A pause starting this close to the stride end moves the stride's cut to
/// where speech resumed: 1.5 s rounded up to whole frames (47 frames,
/// 1.504 s), so the cut stays on the frame grid.
const PAUSE_SEARCH_SAMPLES: u64 =
    ((EnginePolicy::SAMPLE_RATE * 3 / 2).div_ceil(FRAME_SAMPLES) * FRAME_SAMPLES) as u64;

/// Non-speech shorter than two frames (64 ms) is a word gap, not a pause.
const MIN_PAUSE_SAMPLES: u64 = 2 * FRAME_SAMPLES as u64;

/// Closing silence kept at the end of a segment: 100 ms, so a trailing
/// consonant the detector reads as silence still reaches the final pass.
pub(crate) const HANGOVER_SAMPLES: u64 = (EnginePolicy::SAMPLE_RATE / 10) as u64;

/// Audio kept before a segment's first speech frame: 0.5 s, so a soft onset
/// the detector misses still reaches the final pass.
const PRE_ROLL_SAMPLES: u64 = (EnginePolicy::SAMPLE_RATE / 2) as u64;

const _: () = assert!(HANGOVER_SAMPLES < SENTENCE_END_SILENCE_SAMPLES);
const _: () = assert!(SENTENCE_END_SILENCE_SAMPLES < MIN_SILENCE_SAMPLES);
// A stride cut at its earliest pause still holds its successor's overlap.
const _: () = assert!(FORCED_STRIDE_SAMPLES - PAUSE_SEARCH_SAMPLES > FORCED_OVERLAP_SAMPLES as u64);

/// Segmenter state the endpoint rules read and advance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct EndpointState {
    /// First sample of the speech run being tracked, if any.
    pub(crate) speech_start: Option<u64>,
    /// First sample of the silence after the tracked speech, if one began.
    pub(crate) silence_begin: Option<u64>,
    /// End of the last completed segment: everything before this index has
    /// been handed to the final pass (or discarded as a click).
    pub(crate) consumed: u64,
    /// Whether the tracked speech run began where a stride cut speech that
    /// was still going.
    pub(crate) continues_stride: bool,
    /// The tracked run's longest pause in its stride's search band, the
    /// latest of equal ones.
    pause: Option<Pause>,
}

/// Non-speech inside a speech run, ended where speech resumed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Pause {
    begin: u64,
    resumed: u64,
}

impl EndpointState {
    /// Where a segment whose speech begins at `onset` starts.
    fn pre_rolled(self, onset: u64) -> u64 {
        onset.saturating_sub(PRE_ROLL_SAMPLES).max(self.consumed)
    }

    /// The cut candidate once speech resumes at `resumed` in the run that
    /// began at `onset`.
    fn pause_resumed(self, onset: u64, resumed: u64) -> Option<Pause> {
        let band = onset.saturating_add(FORCED_STRIDE_SAMPLES - PAUSE_SEARCH_SAMPLES);
        let needed = self
            .pause
            .map_or(MIN_PAUSE_SAMPLES, |best| best.resumed - best.begin);
        match self.silence_begin {
            Some(begin) if begin >= band && resumed - begin >= needed => {
                Some(Pause { begin, resumed })
            }
            _ => self.pause,
        }
    }
}

/// The scan position the rules decide at.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scan {
    /// First sample of the next analysis frame.
    pub(crate) cursor: u64,
    /// End of the audio classified so far.
    pub(crate) received: u64,
    /// Whether the detector reads the next frame as silence, or `None`
    /// until that whole frame is classified.
    pub(crate) silent: Option<bool>,
    /// Whether the take hints that the tracked speech ends a sentence.
    pub(crate) sentence_end: bool,
}

/// Which rule closed a segment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Rule {
    Silence,
    Stride,
}

/// A segment one of the closing rules ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Closed {
    pub(crate) rule: Rule,
    /// The speech run the detector tracked, from its first speech frame.
    pub(crate) speech: Range<u64>,
    /// The audio to finalize: the speech run with its pre-roll and hangover.
    pub(crate) segment: Range<u64>,
}

/// One decision of the rules.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Advance {
    pub(crate) state: EndpointState,
    /// The next unscanned sample.
    pub(crate) cursor: u64,
    pub(crate) closed: Option<Closed>,
}

/// Applies the endpoint rules at `scan`, or returns `None` while the next
/// decision needs audio that has not arrived.
#[must_use]
pub(crate) fn endpoint(state: EndpointState, scan: Scan) -> Option<Advance> {
    let frame_end = scan.cursor.saturating_add(FRAME_SAMPLES as u64);
    if let Some(onset) = state.speech_start {
        let stride_end = onset.checked_add(FORCED_STRIDE_SAMPLES)?;
        if stride_end <= scan.received && frame_end > stride_end {
            let (cut, continues) = match state.pause {
                Some(pause) => (pause.resumed, true),
                None => (stride_end, state.silence_begin.is_none()),
            };
            return Some(Advance {
                state: EndpointState {
                    speech_start: continues.then_some(cut),
                    silence_begin: state.silence_begin.filter(|_| continues),
                    consumed: cut,
                    continues_stride: continues,
                    pause: None,
                },
                cursor: stride_end,
                closed: Some(Closed {
                    rule: Rule::Stride,
                    speech: onset..cut,
                    segment: state.pre_rolled(onset)..cut,
                }),
            });
        }
    }
    let silent = scan.silent?;
    let mut next = state;
    let closed = match (state.speech_start, silent) {
        (None, true) => None,
        (None, false) => {
            next.speech_start = Some(scan.cursor);
            None
        }
        (Some(onset), false) => {
            next.pause = state.pause_resumed(onset, scan.cursor);
            next.silence_begin = None;
            None
        }
        (Some(onset), true) => {
            let begin = *next.silence_begin.get_or_insert(scan.cursor);
            let short_burst = !state.continues_stride && begin - onset < SHORT_BURST_SAMPLES;
            let closing = if scan.sentence_end || short_burst {
                SENTENCE_END_SILENCE_SAMPLES
            } else {
                MIN_SILENCE_SAMPLES
            };
            (frame_end - begin >= closing).then(|| {
                let end = begin + HANGOVER_SAMPLES;
                next = EndpointState {
                    speech_start: None,
                    silence_begin: None,
                    consumed: end,
                    continues_stride: false,
                    pause: None,
                };
                Closed {
                    rule: Rule::Silence,
                    speech: onset..begin,
                    segment: state.pre_rolled(onset)..end,
                }
            })
        }
    };
    Some(Advance {
        state: next,
        cursor: frame_end,
        closed,
    })
}

#[cfg(test)]
#[path = "segment-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "segment-endpoint-tests.rs"]
mod endpoint_tests;
