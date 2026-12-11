//! Test-only: replays a scripted take through a whole hypothesis session
//! on a scripted runtime, and compares what it sends with saved results
//! (S-23.7, C-9.3). Ported from Vinnie's
//! `stt/api/src/test_fixtures/replay.rs`, with his 9 `scripted-*` scripts
//! and their saved results in `replay/fixtures/`, kept unchanged.
//!
//! Audio is made from the script's speech layout and appended only as far
//! as each event needs, so the take closes a natural final while its event
//! runs; the take hears speech through a detector scripted from the same
//! layout. Each tick runs the session's interim scheduling and stamps its
//! hypothesis with the tick's `at_ms`; each natural final, once applied,
//! sends the session's update for landed text, stamped with its `at_ms`.

use crate::speech::engine::ScriptedDecoder;
use crate::speech::engine::ScriptedModelFactory;
use crate::speech::engine::SpeechDetector;
use crate::speech::realtime::ItemFailure;
use crate::speech::realtime::ItemResult;
use crate::speech::realtime::session::Session;
use crate::speech::realtime::session::fixture::finish;
use crate::speech::realtime::session::fixture::on;
use crate::speech::realtime::session::fixture::runtime_with;
use crate::speech::runtime::Runtime;
use crate::speech::segment::FRAME_SAMPLES;
use base64::Engine as _;
use std::ops::Range;
use std::time::Duration;

const FRAME: u64 = FRAME_SAMPLES as u64;
const SPEECH_SAMPLE: i16 = 16_384;
const SETTLE_TIMEOUT: Duration = Duration::from_secs(5);
const HYPOTHESIS_UPDATE: &str = r#"{"type":"session.update","session":{"type":"transcription","include":["item.input_audio_transcription.hypothesis"]}}"#;

/// One scripted take running through a session.
struct ReplayTake {
    session: Session,
    interim: ScriptedDecoder,
    final_decoder: ScriptedDecoder,
    speech: Vec<Range<u64>>,
    /// The detector the first append gives the take it starts.
    detector: Option<Box<dyn SpeechDetector>>,
    appended: u64,
    interim_decodes: usize,
    final_decodes: usize,
    snapshots: Vec<ReplaySnapshot>,
}

/// Replays `script`: the hypotheses sent and the completed text.
async fn run(script: &ReplayScript) -> Result<ReplayOutcome, ReplayError> {
    let (steps, commit) = timeline(script)?;
    let speech = speech_ranges(script, commit.sample_end)?;
    let (interim, final_decoder) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    let factory = ScriptedModelFactory::new(interim.clone()).with_final(final_decoder.clone());
    let runtime: Runtime = runtime_with(
        factory,
        std::sync::Arc::default(),
        Vec::new(),
        script.window_seconds,
    );
    let mut session = on(&runtime);
    session
        .update_text(HYPOTHESIS_UPDATE)
        .map_err(|_| ReplayError::InvalidScript("the update is refused".to_owned()))?;
    let mut take = ReplayTake {
        session,
        interim,
        final_decoder,
        detector: Some(speech_detector(&speech)),
        speech,
        appended: 0,
        interim_decodes: 0,
        final_decodes: 0,
        snapshots: Vec::new(),
    };
    let outcome = take.replay(&steps, commit).await;
    finish(runtime, take.session).await;
    outcome
}

impl ReplayTake {
    async fn replay(
        &mut self,
        steps: &[Step<'_>],
        commit: &ReplayFinal,
    ) -> Result<ReplayOutcome, ReplayError> {
        for step in steps {
            match step {
                Step::Tick(tick) => self.tick(tick).await?,
                Step::Final(natural) => self.natural_final(natural, commit.sample_end).await?,
            }
        }
        let completed = self.commit_final(commit).await?;
        Ok(ReplayOutcome {
            snapshots: std::mem::take(&mut self.snapshots),
            completed,
        })
    }

    async fn tick(&mut self, tick: &ReplayTick) -> Result<(), ReplayError> {
        let at_ms = tick.at_ms;
        let end = millis_to_samples(tick.audio_end_ms);
        self.append_to(at_ms, end)?;
        if self.segment_closed() {
            return Err(diverged(
                at_ms,
                format!("audio through sample {end} closed a final segment before its final ran"),
            ));
        }
        self.interim.push_text(tick.transcript.clone());
        self.session.schedule_interim()?;
        let event = self.session.finish_interim().await?;
        let requests = self.interim.requests();
        let Some([request]) = requests.get(self.interim_decodes..) else {
            return Err(diverged(at_ms, "the take did not decode the tick's window"));
        };
        self.interim_decodes += 1;
        let decoded = sample_count(request.samples());
        if decoded != millis_to_samples(tick.audio_end_ms.saturating_sub(tick.audio_start_ms)) {
            return Err(diverged(
                at_ms,
                format!(
                    "the tick expects a window starting at {} ms, but the take decoded one starting at {} ms",
                    tick.audio_start_ms,
                    end.saturating_sub(decoded) / SAMPLES_PER_MS
                ),
            ));
        }
        if let Some(event) = event {
            self.snapshots.push(snapshot(at_ms, &event)?);
        }
        Ok(())
    }

    async fn natural_final(&mut self, step: &ReplayFinal, limit: u64) -> Result<(), ReplayError> {
        let at_ms = step.at_ms;
        self.script_final(step);
        while !self.segment_closed() {
            if self.appended >= limit {
                return Err(diverged(
                    at_ms,
                    format!(
                        "the take closed no segment through the commit at sample {limit}; samples {}..{} need trailing silence to close them",
                        step.sample_start, step.sample_end
                    ),
                ));
            }
            let next = (self.appended / FRAME + 1) * FRAME;
            self.append_to(at_ms, next.min(limit))?;
        }
        self.settle(at_ms).await?;
        self.verify_final(step)?;
        let covered = self.session.input().map_or(0, |input| {
            let (finalized, unresolved) = input.take().coverage();
            unresolved.map_or(finalized, |range| range.end)
        });
        if covered != step.sample_end {
            return Err(diverged(
                at_ms,
                format!(
                    "the final expects audio through sample {} finalized or awaiting the next final's overlap, but the take covers through sample {covered}",
                    step.sample_end
                ),
            ));
        }
        if let Some(event) = self.session.finalized_update()? {
            self.snapshots.push(snapshot(at_ms, &event)?);
        }
        Ok(())
    }

    async fn commit_final(&mut self, step: &ReplayFinal) -> Result<String, ReplayError> {
        let at_ms = step.at_ms;
        self.append_to(at_ms, step.sample_end)?;
        if self.segment_closed() {
            return Err(diverged(
                at_ms,
                format!(
                    "audio before the commit at sample {} closed a segment no final covers",
                    step.sample_end
                ),
            ));
        }
        self.script_final(step);
        let receipt = self.session.commit()?;
        self.session.finish_finalization(&receipt.item_id).await?;
        match self.session.drain_results().into_iter().next() {
            Some(ItemResult::Completed { transcript, .. }) => {
                self.verify_final(step)?;
                Ok(transcript)
            }
            Some(ItemResult::Failed { failure, .. }) => {
                let (ItemFailure::Precommit(cause) | ItemFailure::Transcription(cause)) = failure;
                Err(diverged(
                    at_ms,
                    format!("the committed take failed: {cause}"),
                ))
            }
            None => Err(diverged(at_ms, "the commit produced no result")),
        }
    }

    fn append_to(&mut self, at_ms: u64, target: u64) -> Result<(), ReplayError> {
        if target < self.appended {
            return Err(diverged(
                at_ms,
                format!(
                    "the event needs audio through sample {target}, but audio through sample {} is already appended",
                    self.appended
                ),
            ));
        }
        if target > self.appended {
            let payload = pcm_payload(&self.speech, self.appended..target);
            match self.detector.take() {
                Some(detector) => self.session.append_detecting(&payload, detector)?,
                None => self.session.append_base64(&payload)?,
            }
            self.appended = target;
        }
        Ok(())
    }

    fn pending_final_segments(&self) -> usize {
        self.session
            .input()
            .map_or(0, |input| input.take().pending_final_segments())
    }

    fn segment_closed(&self) -> bool {
        self.pending_final_segments() > 0
            || self.final_decoder.requests().len() > self.final_decodes
    }

    async fn settle(&self, at_ms: u64) -> Result<(), ReplayError> {
        tokio::time::timeout(SETTLE_TIMEOUT, async {
            while self.pending_final_segments() > 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .map_err(|_| diverged(at_ms, "the final decode did not settle"))
    }

    /// Queues the final's text, unless it scripts a range the take skips.
    fn script_final(&self, step: &ReplayFinal) {
        if !step.text.is_empty() {
            self.final_decoder.push_text(step.text.clone());
        }
    }

    fn verify_final(&mut self, step: &ReplayFinal) -> Result<(), ReplayError> {
        let requests = self.final_decoder.requests();
        let decodes = requests.get(self.final_decodes..).unwrap_or_default();
        let expected = step.sample_end.saturating_sub(step.sample_start);
        let range = format!("samples {}..{}", step.sample_start, step.sample_end);
        if step.text.is_empty() {
            return match decodes {
                [] => Ok(()),
                _ => Err(diverged(
                    step.at_ms,
                    format!(
                        "the final skips {range}, but the take ran {} final decodes",
                        decodes.len()
                    ),
                )),
            };
        }
        match decodes {
            [request] if sample_count(request.samples()) == expected => {
                self.final_decodes += 1;
                Ok(())
            }
            [request] => Err(diverged(
                step.at_ms,
                format!(
                    "the final expects {range} ({expected} samples) decoded, but the take decoded {} samples",
                    sample_count(request.samples())
                ),
            )),
            _ => Err(diverged(
                step.at_ms,
                format!(
                    "the final expects one decode of {range}, but the take ran {} final decodes",
                    decodes.len()
                ),
            )),
        }
    }
}

/// The 24 kHz PCM16 input for the 16 kHz samples in `output`: loud inside
/// the `speech` runs and silent outside them.
fn pcm_payload(speech: &[Range<u64>], output: Range<u64>) -> String {
    let bytes = (input_samples(output.start)..input_samples(output.end))
        .flat_map(|input| {
            let position = input / 3 * 2 + u64::from(input % 3 != 0);
            let loud = speech.iter().any(|run| run.contains(&position));
            if loud { SPEECH_SAMPLE } else { 0 }.to_le_bytes()
        })
        .collect::<Vec<_>>();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The input samples whose resampling gives the first `output` 16 kHz
/// samples: output `2k` comes with input `3k`, `2k + 1` with `3k + 2`.
const fn input_samples(output: u64) -> u64 {
    output / 2 * 3 + output % 2
}

fn snapshot(
    at_ms: u64,
    event: &crate::speech::realtime::wire::ServerEvent,
) -> Result<ReplaySnapshot, ReplayError> {
    let mut fields = serde_json::to_value(event)?;
    let object = fields
        .as_object_mut()
        .ok_or_else(|| ReplayError::InvalidScript("an update is not a JSON object".to_owned()))?;
    for key in ["event_id", "type", "item_id", "content_index"] {
        object.remove(key);
    }
    object.insert("at_ms".to_owned(), at_ms.into());
    Ok(serde_json::from_value(fields)?)
}

fn sample_count(samples: &[f32]) -> u64 {
    u64::try_from(samples.len()).unwrap_or(u64::MAX)
}

fn diverged(at_ms: u64, detail: impl Into<String>) -> ReplayError {
    ReplayError::Diverged {
        at_ms,
        detail: detail.into(),
    }
}

use crate::speech::engine::EnginePolicy;
use crate::speech::engine::ScriptedDetector;
use serde::Deserialize;

use crate::speech::realtime::session::SessionError;
pub(crate) const SAMPLES_PER_MS: u64 = (EnginePolicy::SAMPLE_RATE / 1_000) as u64;

/// One scripted take: where its audio holds speech, the interim texts and
/// the accurate texts.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplayScript {
    /// The interim window in seconds; the Gateway's default when left out.
    #[serde(default = "default_window_seconds")]
    pub(crate) window_seconds: u64,
    /// Half-open 16 kHz sample ranges with speech; the rest is silent.
    pub(crate) speech_samples: Vec<[u64; 2]>,
    /// One interim text per tick.
    pub(crate) ticks: Vec<ReplayTick>,
    /// The accurate texts in take order; the latest is the commit's.
    pub(crate) finals: Vec<ReplayFinal>,
}

/// One interim tick: the interim pass's text for one window.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplayTick {
    /// When the pass's text is taken.
    pub(crate) at_ms: u64,
    /// Where the window the take chooses starts.
    pub(crate) audio_start_ms: u64,
    /// The audio appended before the tick, where its window ends.
    pub(crate) audio_end_ms: u64,
    /// The interim pass's text.
    pub(crate) transcript: String,
}

/// One accurate pass over a range the take finalizes.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplayFinal {
    /// When the pass is applied.
    pub(crate) at_ms: u64,
    /// The first 16 kHz sample the take decodes for it.
    pub(crate) sample_start: u64,
    /// The end of the decoded range, exclusive.
    pub(crate) sample_end: u64,
    /// The pass's text, or empty for a range the take skips without one.
    pub(crate) text: String,
}

/// One hypothesis event, as the saved results hold it.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplaySnapshot {
    /// The `at_ms` of the tick or natural final that sent it.
    pub(crate) at_ms: u64,
    pub(crate) revision: u64,
    pub(crate) transcript: String,
    pub(crate) finalized: String,
    pub(crate) agreed: String,
    pub(crate) tentative: String,
    pub(crate) audio_start_ms: u64,
    pub(crate) audio_end_ms: u64,
}

/// What a replayed take sent: its hypotheses and its completed text.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplayOutcome {
    pub(crate) snapshots: Vec<ReplaySnapshot>,
    pub(crate) completed: String,
}

/// Why a replay failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReplayError {
    /// The script cannot describe one take.
    #[error("replay script is invalid: {0}")]
    InvalidScript(String),
    /// The take did not do what the script says.
    #[error("replay diverged from its script at {at_ms} ms: {detail}")]
    Diverged { at_ms: u64, detail: String },
    /// A session step failed.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// An event did not read as a hypothesis.
    #[error(transparent)]
    Event(#[from] serde_json::Error),
}

pub(crate) enum Step<'a> {
    Tick(&'a ReplayTick),
    Final(&'a ReplayFinal),
}

impl Step<'_> {
    const fn at_ms(&self) -> u64 {
        match self {
            Self::Tick(tick) => tick.at_ms,
            Self::Final(step) => step.at_ms,
        }
    }
}

/// Every event in time order, and the commit's final split off.
pub(crate) fn timeline(
    script: &ReplayScript,
) -> Result<(Vec<Step<'_>>, &ReplayFinal), ReplayError> {
    if let Some(pair) = script
        .finals
        .windows(2)
        .find(|pair| pair[0].at_ms > pair[1].at_ms)
    {
        return Err(invalid(format!(
            "finals must be listed in ascending at_ms order; found the final at {} ms before the one at {} ms",
            pair[0].at_ms, pair[1].at_ms
        )));
    }
    let mut steps = script
        .ticks
        .iter()
        .map(Step::Tick)
        .chain(script.finals.iter().map(Step::Final))
        .collect::<Vec<_>>();
    steps.sort_by_key(Step::at_ms);
    if let Some(pair) = steps
        .windows(2)
        .find(|pair| pair[0].at_ms() == pair[1].at_ms())
    {
        return Err(invalid(format!(
            "two events share at_ms {}; every tick and final needs its own time",
            pair[0].at_ms()
        )));
    }
    let commit = match steps.pop() {
        Some(Step::Final(commit)) => commit,
        Some(Step::Tick(tick)) => {
            return Err(invalid(format!(
                "the latest event is the tick at {} ms; a take ends with its commit's final",
                tick.at_ms
            )));
        }
        None => return Err(invalid("the script has no events")),
    };
    for step in &steps {
        if let Step::Tick(tick) = step
            && (tick.audio_start_ms > tick.audio_end_ms
                || millis_to_samples(tick.audio_end_ms) > commit.sample_end)
        {
            return Err(invalid(format!(
                "the tick at {} ms needs audio_start_ms <= audio_end_ms <= the commit at sample {}, found {}..{} ms",
                tick.at_ms, commit.sample_end, tick.audio_start_ms, tick.audio_end_ms
            )));
        }
    }
    Ok((steps, commit))
}

pub(crate) fn speech_ranges(
    script: &ReplayScript,
    commit_end: u64,
) -> Result<Vec<Range<u64>>, ReplayError> {
    script
        .speech_samples
        .iter()
        .map(|&[start, end]| {
            if start < end && end <= commit_end {
                Ok(start..end)
            } else {
                Err(invalid(format!(
                    "speech run {start}..{end} must be nonempty and end by the commit at sample {commit_end}"
                )))
            }
        })
        .collect()
}

/// A detector that hears speech exactly in `speech`, whatever the
/// synthesized audio's loudness.
pub(crate) fn speech_detector(speech: &[Range<u64>]) -> Box<dyn SpeechDetector> {
    let index = |sample: u64| usize::try_from(sample).unwrap_or(usize::MAX);
    let runs = speech.iter().map(|run| (index(run.start), index(run.end)));
    Box::new(ScriptedDetector::new(runs))
}

pub(crate) const fn millis_to_samples(millis: u64) -> u64 {
    millis.saturating_mul(SAMPLES_PER_MS)
}

const fn default_window_seconds() -> u64 {
    15
}

fn invalid(detail: impl Into<String>) -> ReplayError {
    ReplayError::InvalidScript(detail.into())
}

#[cfg(test)]
#[path = "replay-tests.rs"]
mod tests;
