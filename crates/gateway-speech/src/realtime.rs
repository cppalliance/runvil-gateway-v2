//! The live connection `GET /v1/realtime?intent=transcription` (C-9.1,
//! S-23.1): its upgrade request's query check (`query`), the open
//! sessions' places (`registry`), a session's connection (`socket`),
//! the session itself ([`session`]: its input, items and results) and its
//! events ([`wire`]), ported from Vinnie's `stt/api/src/realtime/`.

#[cfg(test)]
mod replay;
mod session;
pub(crate) mod wire;

pub use self::session::Session as RealtimeSession;
use self::wire::{ClientError, OutgoingEvent};
use crate::error::SessionError;

/// WebSocket close instruction emitted when a Realtime session terminates due
/// to Gateway shutdown (`1001`) or an unrecoverable internal failure (`1011`).
#[derive(Debug)]
pub struct CloseReason {
    /// Server events (any completed transcript/error events queued before the
    /// failure, followed by `internal_error` on `1011`) to flush in order
    /// before sending the WebSocket close frame.
    pub events: Vec<OutgoingEvent>,
    /// RFC 6455 close status code (`1001` Going Away or `1011` Internal Error).
    pub code: u16,
    /// Short close reason phrase.
    pub reason: &'static str,
}

impl CloseReason {
    pub(crate) const fn away() -> Self {
        Self {
            events: Vec::new(),
            code: 1001,
            reason: "the gateway is stopping",
        }
    }

    pub(crate) const fn internal(events: Vec<OutgoingEvent>) -> Self {
        Self {
            events,
            code: 1011,
            reason: "the gateway ended the session",
        }
    }
}

/// Builds the 1011 `CloseReason` (`internal_error` event + 1011 close code) for
/// WebSocket transport tests.
#[cfg(any(test, feature = "test-support", debug_assertions))]
#[doc(hidden)]
#[must_use]
pub fn test_session_internal_close() -> CloseReason {
    CloseReason::internal(vec![OutgoingEvent::from_error(
        ClientError::internal(None),
        "evt_1",
    )])
}

/// Background Tokio task paired with an atomic completion flag that is set
/// (`Release`) immediately *before* notifying a session's [`tokio::sync::Notify`].
///
/// Constructing the `SignalOnDrop` guard *outside* `tokio::spawn` ensures that:
/// 1. An unpolled task aborted via `abort()` still drops the guard, marks
///    `done = true`, and fires `notify_one()`.
/// 2. On multi-threaded runtimes, a consumer waking from `notified().await`
///    always observes `is_ready() == true` without racing Tokio's post-poll
///    `JoinHandle::is_finished()` state bit.
#[derive(Debug)]
pub(crate) struct TrackedTask<T> {
    handle: tokio::task::JoinHandle<T>,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

struct SignalOnDrop {
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    notify: std::sync::Arc<tokio::sync::Notify>,
}

impl Drop for SignalOnDrop {
    fn drop(&mut self) {
        self.done.store(true, std::sync::atomic::Ordering::Release);
        self.notify.notify_one();
    }
}

impl<T: Send + 'static> TrackedTask<T> {
    pub(in crate::realtime) fn spawn<F>(
        completions: &std::sync::Arc<tokio::sync::Notify>,
        future: F,
    ) -> Self
    where
        F: std::future::Future<Output = T> + Send + 'static,
    {
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let guard = SignalOnDrop {
            done: std::sync::Arc::clone(&done),
            notify: std::sync::Arc::clone(completions),
        };
        let handle = tokio::spawn(async move {
            let _guard = guard;
            future.await
        });
        Self { handle, done }
    }

    pub(in crate::realtime) fn is_ready(&self) -> bool {
        self.done.load(std::sync::atomic::Ordering::Acquire) || self.handle.is_finished()
    }

    pub(in crate::realtime) fn abort(&self) {
        self.handle.abort();
    }

    pub(in crate::realtime) fn into_handle(self) -> tokio::task::JoinHandle<T> {
        self.handle
    }

    pub(in crate::realtime) fn handle_mut(&mut self) -> &mut tokio::task::JoinHandle<T> {
        &mut self.handle
    }
}
/// The `error` event's `error` for `error`, answering the client event
/// `client_event_id`.
pub(in crate::realtime) fn session_error(
    error: &SessionError,
    client_event_id: Option<String>,
) -> ClientError {
    let request = |code, message: &str| {
        ClientError::request(code, message, Some("audio"), client_event_id.clone())
    };
    match error {
        SessionError::InvalidBase64(_) => {
            request("invalid_base64_audio", "Audio must be valid Base64")
        }
        SessionError::AppendTooLarge { .. } => request(
            "audio_append_too_large",
            "Decoded audio exceeds the 15 MiB append limit",
        ),
        SessionError::IncompletePcm16Sample => request(
            "invalid_pcm_audio",
            "PCM16 audio ends with an incomplete sample",
        ),
        SessionError::BufferTooLong {
            maximum_seconds,
            retained_ms,
            requested_ms,
        } => ClientError::overload(
            "too_much_unfinalized_audio",
            format!(
                "Unfinalized audio exceeds {maximum_seconds} seconds: {retained_ms} ms retained, {requested_ms} ms requested"
            ),
            Some("audio"),
            client_event_id,
        ),
        SessionError::CommitTooShort { .. } | SessionError::NoInput => request(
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
        | SessionError::ItemNotFinalizing
        | SessionError::ItemFinalizationTask(_)
        | SessionError::MailboxTerminalAlreadySet
        | SessionError::MailboxUnknownItem => ClientError::internal(client_event_id),
    }
}

/// Whether the upgrade request's `query` is exactly `intent=transcription`.
#[must_use]
pub fn accepted(query: Option<&str>) -> bool {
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

use crate::realtime_registry::Registration;
use std::sync::Arc;
use tokio::task::JoinHandle;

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
    pub(crate) fn set_terminal(&mut self, result: ItemResult) -> Result<(), SessionError> {
        let item_id = result.item_id().to_owned();
        let slot = self
            .slots
            .get_mut(&item_id)
            .ok_or(SessionError::MailboxUnknownItem)?;
        if slot.is_some() {
            return Err(SessionError::MailboxTerminalAlreadySet);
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

use crate::take::Take;
use crate::take::TakeFailure;
pub(crate) type FinalizationTask = TrackedTask<Result<String, Arc<TakeFailure>>>;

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
        completions: &Arc<tokio::sync::Notify>,
    ) -> (Self, Option<Arc<TakeFailure>>) {
        let pending_failure = sealed.take.pending_failure();
        let finalization = if pending_failure.is_none() {
            sealed
                .take
                .finalization()
                .map(|fut| TrackedTask::spawn(completions, fut))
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
    pub(crate) fn replace_finalization_for_test(&mut self, task: FinalizationTask) {
        if let Some(previous) = self.finalization.replace(task) {
            previous.abort();
        }
    }

    #[cfg(test)]
    pub(crate) const fn is_finalizing(&self) -> bool {
        self.finalization.is_some()
    }

    pub(crate) fn finalization_finished(&self) -> bool {
        self.finalization
            .as_ref()
            .is_some_and(TrackedTask::is_ready)
    }

    /// Awaits the completion and gives the item's result. Cancelling the
    /// wait leaves the task in place for the next one.
    pub(crate) async fn finish_finalization(&mut self) -> Result<ItemResult, SessionError> {
        let task = self
            .finalization
            .as_mut()
            .ok_or(SessionError::ItemNotFinalizing)?;
        let outcome = task
            .handle_mut()
            .await
            .map_err(SessionError::ItemFinalizationTask)?;
        self.finalization = None;
        let result = match outcome {
            Ok(transcript) => self.completed(transcript),
            Err(failure) => self.failed(ItemFailure::Transcription(failure.to_string())),
        };
        result.ok_or(SessionError::MailboxTerminalAlreadySet)
    }

    pub(crate) fn take_finalization(
        &mut self,
    ) -> Option<JoinHandle<Result<String, Arc<TakeFailure>>>> {
        self.finalization.take().map(TrackedTask::into_handle)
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

use crate::audio::AudioBuffer;

use crate::prompt::prompt_terms;
use crate::runtime::Lease;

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

    /// Whether the session asked for the hypothesis event.
    pub(crate) const fn include_hypothesis(&self) -> bool {
        self.hypothesis
    }
}

/// The terms every pass of a take is steered by: the `[stt] vocabulary`
/// first, so a glossary cut to whisper's room keeps it, then the
/// session prompt's terms.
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
        completions: Option<Arc<tokio::sync::Notify>>,
    ) -> Result<Self, SessionError> {
        let mut audio = AudioBuffer::default();
        audio.append_base64(payload)?;
        let guidance = guidance(&engine, &snapshot);
        let take = Take::new_notifying(guidance.clone(), engine, completions)
            .unwrap_or_else(|error| Take::failed(guidance, TakeFailure::Speech(error)));
        Self::from_audio_and_take(item_id, snapshot, audio, take)
    }

    /// [`Self::first_append`] for a take that hears speech with `detector`.
    #[cfg(test)]
    pub(crate) fn first_append_detecting(
        item_id: String,
        snapshot: InputSnapshot,
        engine: Lease,
        payload: &str,
        detector: Box<dyn crate::engine::SpeechDetector>,
    ) -> Result<Self, SessionError> {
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
    ) -> Result<Self, SessionError> {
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
    ) -> Result<Self, SessionError> {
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
    pub(crate) fn append_base64(&mut self, payload: &str) -> Result<(), SessionError> {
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

    pub(crate) fn validate_commit(&self) -> Result<(), SessionError> {
        self.audio.validate_commit()
    }

    /// Moves the last audio into the take; on a refusal the input comes
    /// back unchanged with the error.
    pub(crate) fn seal(self) -> Result<SealedInput, Box<(Self, SessionError)>> {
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
