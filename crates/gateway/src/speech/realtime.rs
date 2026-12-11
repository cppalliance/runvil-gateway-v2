//! The live connection `GET /v1/realtime?intent=transcription` (C-9.1,
//! S-23.1): its upgrade request's query check (`query`), the open
//! sessions' places (`registry`), a session's connection (`socket`),
//! the session itself ([`session`]: its input, items and results) and its
//! events ([`wire`]), ported from Vinnie's `stt/api/src/realtime/`.

#[cfg(test)]
mod replay;
mod session;
pub(super) mod socket;
mod wire;

use self::session::SessionError;
use self::wire::ClientError;
use crate::speech::audio::AudioError;
/// The `error` event's `error` for `error`, answering the client event
/// `client_event_id`.
pub(in crate::speech::realtime) fn session_error(
    error: &SessionError,
    client_event_id: Option<String>,
) -> ClientError {
    let request = |code, message: &str| {
        ClientError::request(code, message, Some("audio"), client_event_id.clone())
    };
    match error {
        SessionError::Audio(AudioError::InvalidBase64(_)) => {
            request("invalid_base64_audio", "Audio must be valid Base64")
        }
        SessionError::Audio(AudioError::AppendTooLarge { .. }) => request(
            "audio_append_too_large",
            "Decoded audio exceeds the 15 MiB append limit",
        ),
        SessionError::Audio(AudioError::IncompletePcm16Sample) => request(
            "invalid_pcm_audio",
            "PCM16 audio ends with an incomplete sample",
        ),
        SessionError::Audio(AudioError::BufferTooLong {
            maximum_seconds,
            retained_ms,
            requested_ms,
        }) => ClientError::overload(
            "too_much_unfinalized_audio",
            format!(
                "Unfinalized audio exceeds {maximum_seconds} seconds: {retained_ms} ms retained, {requested_ms} ms requested"
            ),
            Some("audio"),
            client_event_id,
        ),
        SessionError::Audio(AudioError::CommitTooShort { .. }) | SessionError::NoInput => request(
            "audio_too_short",
            "A commit requires at least 100 ms of audio",
        ),
        SessionError::CommittedItemsAtCapacity => ClientError::overload(
            "too_many_committed_items",
            "At most four committed items may finalize concurrently",
            None,
            client_event_id,
        ),
        SessionError::PendingPrecommitFailure(_) => request(
            "precommit_transcription_failed",
            "Further appends are rejected after accurate precommit failure",
        ),
        SessionError::CancelJoinAtCapacity => ClientError::overload(
            "audio_queue_lag",
            "Audio queue lag exceeds two seconds",
            Some("audio"),
            client_event_id,
        ),
        SessionError::CanceledTaskFailed
        | SessionError::AppendTaskFailed
        | SessionError::Inference(_)
        | SessionError::Finalization(_)
        | SessionError::Mailbox(_) => ClientError::internal(client_event_id),
    }
}

/// Whether the upgrade request's `query` is exactly `intent=transcription`.
pub(in crate::speech) fn accepted(query: Option<&str>) -> bool {
    let Some(query) = query.filter(|query| !query.is_empty()) else {
        return false;
    };
    let mut intent = None;
    for parameter in query.split('&') {
        let mut parts = parameter.split('=');
        let name = parts.next().unwrap_or_default();
        let Some(value) = parts.next() else {
            return false;
        };
        if name != "intent" || value.is_empty() || parts.next().is_some() {
            return false;
        }
        if intent.replace(value).is_some() {
            return false;
        }
    }
    intent == Some("transcription")
}

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use tokio::task::JoinHandle;
/// The most sessions open at once (S-23.7).
const MAX_SESSIONS: usize = 8;

/// The count of places taken.
#[derive(Clone, Debug, Default)]
pub(crate) struct Registry {
    taken: Arc<Mutex<usize>>,
}

impl Registry {
    /// Takes a place, or `None` when all 8 are taken; there is no queue.
    pub(crate) fn register(&self) -> Option<Registration> {
        let mut taken = lock(&self.taken);
        if *taken == MAX_SESSIONS {
            return None;
        }
        *taken += 1;
        Some(Registration {
            taken: Some(Arc::clone(&self.taken)),
        })
    }

    /// The places taken now.
    #[cfg(test)]
    pub(crate) fn active(&self) -> usize {
        *lock(&self.taken)
    }
}

/// One session's place, given back when it drops.
#[derive(Debug)]
pub(crate) struct Registration {
    taken: Option<Arc<Mutex<usize>>>,
}

impl Registration {
    /// Cancels the closed session's passes and keeps the place until they
    /// have ended.
    pub(crate) fn retire<T, U>(&mut self, interim: Vec<JoinHandle<T>>, finals: Vec<JoinHandle<U>>)
    where
        T: Send + 'static,
        U: Send + 'static,
    {
        interim.iter().for_each(JoinHandle::abort);
        finals.iter().for_each(JoinHandle::abort);
        if interim.is_empty() && finals.is_empty() {
            return;
        }
        // Outside the runtime (it is going away) the place goes back now.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let Some(taken) = self.taken.take() else {
            return;
        };
        runtime.spawn(async move {
            let panicked = joined(interim).await + joined(finals).await;
            if panicked > 0 {
                tracing::warn!(panicked, "a closed live session's pass had panicked");
            }
            release(&taken);
        });
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(taken) = self.taken.take() {
            release(&taken);
        }
    }
}

/// Waits for every task; the count of those that panicked (a cancelled
/// one is expected).
async fn joined<T>(tasks: Vec<JoinHandle<T>>) -> usize {
    let mut panicked = 0;
    for task in tasks {
        if task.await.is_err_and(|error| !error.is_cancelled()) {
            panicked += 1;
        }
    }
    panicked
}

fn release(taken: &Mutex<usize>) {
    let mut taken = lock(taken);
    *taken = taken.saturating_sub(1);
}

fn lock(taken: &Mutex<usize>) -> std::sync::MutexGuard<'_, usize> {
    taken.lock().unwrap_or_else(PoisonError::into_inner)
}

use std::collections::HashMap;
use std::collections::VecDeque;
/// Why an item failed. The cause goes to the log only: the client gets
/// S-23.10's fixed text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ItemFailure {
    /// The accurate pass over a finished stretch failed before the commit.
    Precommit(String),
    /// The item's transcription failed after the commit.
    Transcription(String),
}

/// An item's final result.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ItemResult {
    Completed {
        item_id: String,
        transcript: String,
        seconds: f64,
    },
    Failed {
        item_id: String,
        failure: ItemFailure,
    },
}

impl ItemResult {
    pub(crate) fn item_id(&self) -> &str {
        match self {
            Self::Completed { item_id, .. } | Self::Failed { item_id, .. } => item_id,
        }
    }
}

/// A result for an item the mailbox does not hold, or a second one.
#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum MailboxError {
    #[error("the committed item already reached a terminal outcome")]
    TerminalAlreadySet,
    #[error("the committed item is not active")]
    UnknownItem,
}

#[derive(Debug, Default)]
pub(crate) struct ResultMailbox {
    slots: HashMap<String, Option<ItemResult>>,
    order: VecDeque<String>,
}

impl ResultMailbox {
    /// Makes room for the committed item `item_id`'s result.
    pub(crate) fn reserve_item(&mut self, item_id: &str) {
        self.slots.insert(item_id.to_owned(), None);
    }

    /// Holds `result` for its item, refused for an unknown item or a
    /// second result.
    pub(crate) fn set_terminal(&mut self, result: ItemResult) -> Result<(), MailboxError> {
        let item_id = result.item_id().to_owned();
        let slot = self
            .slots
            .get_mut(&item_id)
            .ok_or(MailboxError::UnknownItem)?;
        if slot.is_some() {
            return Err(MailboxError::TerminalAlreadySet);
        }
        *slot = Some(result);
        self.order.push_back(item_id);
        Ok(())
    }

    /// The results held, oldest first; their items leave the mailbox.
    pub(crate) fn drain(&mut self) -> Vec<ItemResult> {
        let mut drained = Vec::new();
        while let Some(item_id) = self.order.pop_front() {
            if let Some(Some(result)) = self.slots.remove(&item_id) {
                drained.push(result);
            }
        }
        drained
    }
}

use crate::speech::take::Take;
use crate::speech::take::TakeFailure;
pub(crate) type FinalizationTask = JoinHandle<Result<String, Arc<TakeFailure>>>;

/// A committed item's completion that could not be awaited.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FinalizationError {
    #[error("the committed item has no active finalization")]
    NotFinalizing,
    #[error("committed item finalization task failed")]
    Task(#[source] tokio::task::JoinError),
    #[error("the committed item already reached a terminal outcome")]
    TerminalAlreadySet,
}

/// The ids a commit gives: the new item's and the one before it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CommitReceipt {
    pub(crate) item_id: String,
    pub(crate) previous_item_id: Option<String>,
}

#[derive(Debug)]
pub(crate) struct CommittedItem {
    id: String,
    previous_item_id: Option<String>,
    #[cfg(test)]
    snapshot: InputSnapshot,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "kept until the item ends: its passes run in it")
    )]
    take: Take,
    duration_seconds: f64,
    finalization: Option<FinalizationTask>,
    terminal: bool,
}

impl CommittedItem {
    /// The item `sealed` becomes, and the failure its take already had
    /// (then nothing more is transcribed).
    pub(crate) fn from_sealed(
        sealed: SealedInput,
        previous_item_id: Option<String>,
    ) -> (Self, Option<Arc<TakeFailure>>) {
        let pending_failure = sealed.take.pending_failure();
        let finalization = if pending_failure.is_none() {
            sealed.take.finalization().map(tokio::spawn)
        } else {
            None
        };
        let item = Self {
            id: sealed.item_id,
            previous_item_id,
            #[cfg(test)]
            snapshot: sealed.snapshot,
            take: sealed.take,
            duration_seconds: sealed.duration_seconds,
            finalization,
            terminal: false,
        };
        (item, pending_failure)
    }

    pub(crate) fn receipt(&self) -> CommitReceipt {
        CommitReceipt {
            item_id: self.id.clone(),
            previous_item_id: self.previous_item_id.clone(),
        }
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    #[cfg(test)]
    pub(crate) const fn snapshot(&self) -> &InputSnapshot {
        &self.snapshot
    }

    #[cfg(test)]
    pub(crate) const fn take(&self) -> &Take {
        &self.take
    }

    #[cfg(test)]
    pub(crate) const fn is_finalizing(&self) -> bool {
        self.finalization.is_some()
    }

    pub(crate) fn finalization_finished(&self) -> bool {
        self.finalization
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
    }

    /// Awaits the completion and gives the item's result. Cancelling the
    /// wait leaves the task in place for the next one.
    pub(crate) async fn finish_finalization(&mut self) -> Result<ItemResult, FinalizationError> {
        let task = self
            .finalization
            .as_mut()
            .ok_or(FinalizationError::NotFinalizing)?;
        let outcome = task.await.map_err(FinalizationError::Task)?;
        self.finalization = None;
        let result = match outcome {
            Ok(transcript) => self.completed(transcript),
            Err(failure) => self.failed(ItemFailure::Transcription(failure.to_string())),
        };
        result.ok_or(FinalizationError::TerminalAlreadySet)
    }

    pub(crate) fn take_finalization(&mut self) -> Option<FinalizationTask> {
        self.finalization.take()
    }

    /// The completed result, once; `None` when the item already ended.
    pub(crate) fn completed(&mut self, transcript: String) -> Option<ItemResult> {
        if std::mem::replace(&mut self.terminal, true) {
            return None;
        }
        Some(ItemResult::Completed {
            item_id: self.id.clone(),
            transcript,
            seconds: self.duration_seconds,
        })
    }

    /// The failed result, once; `None` when the item already ended.
    pub(crate) fn failed(&mut self, failure: ItemFailure) -> Option<ItemResult> {
        if std::mem::replace(&mut self.terminal, true) {
            return None;
        }
        Some(ItemResult::Failed {
            item_id: self.id.clone(),
            failure,
        })
    }
}

impl Drop for CommittedItem {
    fn drop(&mut self) {
        if let Some(task) = &self.finalization {
            task.abort();
        }
    }
}

use crate::speech::audio::AudioBuffer;

use crate::speech::prompt_terms;
use crate::speech::runtime::Lease;

/// The session's settings an input keeps from its first append, so a
/// later `session.update` changes only the next input.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct InputSnapshot {
    prompt: String,
    hypothesis: bool,
}

impl InputSnapshot {
    pub(crate) fn new(prompt: String, hypothesis: bool) -> Self {
        Self { prompt, hypothesis }
    }

    #[cfg(test)]
    pub(crate) fn prompt(&self) -> &str {
        &self.prompt
    }

    /// Whether the session asked for the hypothesis event (S-23.1).
    pub(crate) const fn include_hypothesis(&self) -> bool {
        self.hypothesis
    }
}

/// The terms every pass of a take is steered by: the `[stt] vocabulary`
/// first, so a glossary cut to whisper's room keeps it, then the
/// session prompt's terms (S-23.2).
fn guidance(engine: &Lease, snapshot: &InputSnapshot) -> Vec<String> {
    let mut guidance = engine.guidance().to_vec();
    guidance.extend(prompt_terms(&snapshot.prompt));
    guidance
}

#[derive(Debug)]
pub(crate) struct UncommittedInput {
    item_id: String,
    snapshot: InputSnapshot,
    audio: AudioBuffer,
    take: Take,
}

/// An input whose last audio is in its take, ready to become an item.
#[derive(Debug)]
pub(crate) struct SealedInput {
    pub(crate) item_id: String,
    #[cfg(test)]
    pub(crate) snapshot: InputSnapshot,
    pub(crate) take: Take,
    pub(crate) duration_seconds: f64,
}

impl UncommittedInput {
    /// The input a first append opens. A take whose detector does not open
    /// never starts; its failure waits for the next append and the commit.
    /// Blocks its thread (the take opens its detector): call it in
    /// `spawn_blocking`.
    pub(crate) fn first_append(
        item_id: String,
        snapshot: InputSnapshot,
        engine: Lease,
        payload: &str,
    ) -> Result<Self, AudioError> {
        let mut audio = AudioBuffer::default();
        audio.append_base64(payload)?;
        let guidance = guidance(&engine, &snapshot);
        let take = Take::new(guidance.clone(), engine)
            .unwrap_or_else(|error| Take::failed(guidance, TakeFailure::Detector(error)));
        Self::from_audio_and_take(item_id, snapshot, audio, take)
    }

    /// [`Self::first_append`] for a take that hears speech with `detector`.
    #[cfg(test)]
    pub(crate) fn first_append_detecting(
        item_id: String,
        snapshot: InputSnapshot,
        engine: Lease,
        payload: &str,
        detector: Box<dyn crate::speech::engine::SpeechDetector>,
    ) -> Result<Self, AudioError> {
        let mut audio = AudioBuffer::default();
        audio.append_base64(payload)?;
        let take = Take::with_detector(guidance(&engine, &snapshot), Some(engine), detector);
        Self::from_audio_and_take(item_id, snapshot, audio, take)
    }

    /// [`Self::first_append`] for a take that holds at most `limit` samples.
    #[cfg(test)]
    pub(crate) fn first_append_with_pcm_limit(
        item_id: String,
        snapshot: InputSnapshot,
        engine: Lease,
        payload: &str,
        limit: usize,
    ) -> Result<Self, AudioError> {
        let mut audio = AudioBuffer::default();
        audio.append_base64(payload)?;
        let take = Take::with_pcm_limit(guidance(&engine, &snapshot), Some(engine), limit);
        Self::from_audio_and_take(item_id, snapshot, audio, take)
    }

    fn from_audio_and_take(
        item_id: String,
        snapshot: InputSnapshot,
        mut audio: AudioBuffer,
        take: Take,
    ) -> Result<Self, AudioError> {
        take.append(audio.take_resampled())?;
        take.submit_closed_segments();
        Ok(Self {
            item_id,
            snapshot,
            audio,
            take,
        })
    }

    /// Appends `payload`; a refused append changes nothing. Classifies the
    /// audio, so it blocks its thread for as long as that takes.
    pub(crate) fn append_base64(&mut self, payload: &str) -> Result<(), AudioError> {
        let mut audio = self.audio.clone();
        audio.append_base64(payload)?;
        self.take.append(audio.take_resampled())?;
        self.audio = audio;
        self.take.submit_closed_segments();
        Ok(())
    }

    pub(crate) fn item_id(&self) -> &str {
        &self.item_id
    }

    pub(crate) const fn snapshot(&self) -> &InputSnapshot {
        &self.snapshot
    }

    pub(crate) const fn take(&self) -> &Take {
        &self.take
    }

    #[cfg(test)]
    pub(crate) const fn input_samples(&self) -> u64 {
        self.audio.input_samples
    }

    pub(crate) fn pending_failure(&self) -> Option<Arc<TakeFailure>> {
        self.take.pending_failure()
    }

    #[cfg(test)]
    pub(crate) fn record_pending_failure(&mut self, failure: TakeFailure) {
        self.take.record_failure(failure);
    }

    pub(crate) fn validate_commit(&self) -> Result<(), AudioError> {
        self.audio.validate_commit()
    }

    /// Moves the last audio into the take; on a refusal the input comes
    /// back unchanged with the error.
    pub(crate) fn seal(self) -> Result<SealedInput, Box<(Self, AudioError)>> {
        let mut audio = self.audio.clone();
        let committed = audio.commit_validated();
        let duration_seconds = committed.duration_seconds();
        if let Err(error) = self.take.append(committed.into_samples()) {
            return Err(Box::new((self, error)));
        }
        Ok(SealedInput {
            item_id: self.item_id,
            #[cfg(test)]
            snapshot: self.snapshot,
            take: self.take,
            duration_seconds,
        })
    }
}

#[cfg(test)]
#[path = "realtime-errors-tests.rs"]
mod errors_tests;

#[cfg(test)]
#[path = "realtime-registry-tests.rs"]
mod registry_tests;
