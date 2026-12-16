//! One live session: the input being recorded, its interim passes
//! and the committed items still finishing. Ported from Vinnie's
//! `stt/api/src/realtime/session.rs` and `session/`: the state
//! (`state`), commits and items' results (`items`), and the server
//! events a session composes and its interim scheduling (`events`).
//!
//! An append runs in `spawn_blocking`: it decodes, resamples and
//! classifies the audio, and the first one opens the take's
//! voice-activity detector (which reads its model file), so a large
//! append never holds up the Gateway's one runtime thread.

use crate::realtime::CloseReason;
use crate::realtime::CommittedItem;
use crate::realtime::InputSnapshot;
use crate::realtime::TrackedTask;
use crate::realtime::UncommittedInput;
use crate::realtime::session_error;
use crate::realtime::wire::{ClientError, ClientEvent, OutgoingEvent};
use crate::runtime::Lease;

/// Where an append goes: a new input opens with this id, settings, runtime,
/// and completion notifier when none is open.
type Opening = Option<(String, InputSnapshot, Lease, Arc<tokio::sync::Notify>)>;

impl Session {
    /// Applies a `session.update` that was read whole.
    pub(super) fn update(&mut self, patch: crate::realtime::wire::SessionPatch) {
        self.effective.apply(patch);
    }

    /// Applies the `session.update` `text`, for tests.
    #[cfg(test)]
    pub(super) fn update_text(
        &mut self,
        text: &str,
    ) -> Result<(), crate::realtime::wire::ClientError> {
        let crate::realtime::wire::ClientEvent::SessionUpdate { patch, .. } =
            crate::realtime::wire::parse(text)?
        else {
            return Err(crate::realtime::wire::ClientError::internal(None));
        };
        self.update(patch);
        Ok(())
    }

    /// Appends base64 PCM16 `payload` off the runtime thread; the
    /// first append of an input opens it. A refused append changes
    /// nothing.
    pub(super) async fn append(&mut self, payload: String) -> Result<(), SessionError> {
        let (input, opening) = self.prepare_append()?;
        let appended =
            tokio::task::spawn_blocking(move || append_to(input, opening, &payload)).await;
        let (input, result) = appended.map_err(|_| SessionError::AppendTaskFailed)?;
        self.input = input;
        result
    }

    /// [`Self::append`] on this thread, for tests.
    #[cfg(test)]
    pub(super) fn append_base64(&mut self, payload: &str) -> Result<(), SessionError> {
        let (input, opening) = self.prepare_append()?;
        let (input, result) = append_to(input, opening, payload);
        self.input = input;
        result
    }

    /// Appends like [`Self::append_base64`], except that a take this
    /// append starts hears speech with `detector`.
    #[cfg(test)]
    pub(super) fn append_detecting(
        &mut self,
        payload: &str,
        detector: Box<dyn crate::engine::SpeechDetector>,
    ) -> Result<(), SessionError> {
        if self.input.is_some() {
            return self.append_base64(payload);
        }
        let item_id = self.ids.item();
        let input = UncommittedInput::first_append_detecting(
            item_id,
            self.input_snapshot(),
            self.engine.clone(),
            payload,
            detector,
        )?;
        self.input = Some(input);
        Ok(())
    }

    /// The input to append to, or what opens one; an input whose accurate
    /// pass failed refuses more audio.
    fn prepare_append(&mut self) -> Result<(Option<UncommittedInput>, Opening), SessionError> {
        if let Some(failure) = self
            .input
            .as_ref()
            .and_then(UncommittedInput::pending_failure)
        {
            return Err(SessionError::PendingPrecommitFailure(failure));
        }
        if self.input.is_some() {
            return Ok((self.input.take(), None));
        }
        let opening = (
            self.ids.item(),
            self.input_snapshot(),
            self.engine.clone(),
            Arc::clone(&self.completions),
        );
        Ok((None, Some(opening)))
    }

    fn input_snapshot(&self) -> InputSnapshot {
        InputSnapshot::new(
            self.effective.prompt().to_owned(),
            self.effective.hypothesis(),
        )
    }

    #[cfg(test)]
    pub(super) const fn input(&self) -> Option<&UncommittedInput> {
        self.input.as_ref()
    }

    /// Drops the input and its interim pass (`input_audio_buffer.clear`).
    pub(super) fn clear(&mut self) -> Result<(), SessionError> {
        if self.input.is_none() {
            return Ok(());
        }
        self.retire_interim()?;
        self.input = None;
        self.standard_interim_sent.clear();
        self.standard_interim_committed.clear();
        self.hypothesis_revision = 0;
        self.last_hypothesis = None;
        self.shown_finalized_seq = 0;
        self.hypothesis_window_end = 0;
        Ok(())
    }

    /// Cancels the interim pass in flight, kept to be waited for, and moves
    /// to a new epoch; refused when 8 cancelled passes are still unfinished.
    fn retire_interim(&mut self) -> Result<(), SessionError> {
        if self.interim_task.is_some() && self.canceled_tasks.len() == CANCELLED_PASS_CAPACITY {
            return Err(SessionError::CancelJoinAtCapacity);
        }
        self.invalidate_epoch();
        if let Some(task) = self.interim_task.take() {
            task.abort();
            self.canceled_tasks.push(task);
        }
        self.last_interim_end = None;
        Ok(())
    }

    pub(super) fn begin_interim(&mut self) -> Result<InterimEpoch, SessionError> {
        if self.input.is_none() {
            return Err(SessionError::NoInput);
        }
        let epoch = InterimEpoch(self.next_epoch);
        self.next_epoch = self.next_epoch.wrapping_add(1);
        self.current_epoch = Some(epoch);
        Ok(epoch)
    }

    /// Runs `task` as the interim pass, for tests.
    #[cfg(test)]
    pub(super) fn spawn_interim<F>(&mut self, task: F) -> Result<InterimEpoch, SessionError>
    where
        F: std::future::Future<Output = String> + Send + 'static,
    {
        if self.interim_task.is_some() && self.canceled_tasks.len() == CANCELLED_PASS_CAPACITY {
            return Err(SessionError::CancelJoinAtCapacity);
        }
        if let Some(previous) = self.interim_task.take() {
            previous.abort();
            self.canceled_tasks.push(previous);
        }
        let epoch = self.begin_interim()?;
        self.interim_task = Some(TrackedTask::spawn(&self.completions, async move {
            InterimTaskOutput::Fixture(epoch, task.await)
        }));
        Ok(epoch)
    }

    /// A test's interim text as a delta, unless its epoch has passed.
    #[cfg(test)]
    pub(super) fn accept_interim(
        &mut self,
        epoch: InterimEpoch,
        transcript: String,
    ) -> Option<crate::realtime::wire::ServerEvent> {
        if self.current_epoch != Some(epoch) {
            return None;
        }
        let item_id = self.input.as_ref()?.item_id().to_owned();
        Some(crate::realtime::wire::ServerEvent::transcription_delta(
            self.ids.event(),
            item_id,
            transcript,
        ))
    }

    /// Awaits the interim pass in flight and gives its update.
    pub(super) async fn finish_interim(
        &mut self,
    ) -> Result<Option<crate::realtime::wire::ServerEvent>, SessionError> {
        let Some(task) = self.interim_task.as_mut() else {
            return Ok(None);
        };
        let result = task.handle_mut().await;
        self.interim_task = None;
        match result.map_err(|_| SessionError::CanceledTaskFailed)? {
            #[cfg(test)]
            InterimTaskOutput::Fixture(epoch, transcript) => {
                Ok(self.accept_interim(epoch, transcript))
            }
            output @ InterimTaskOutput::Decode { .. } => self.accept_scheduled_interim(output),
        }
    }

    pub(super) fn interim_finished(&self) -> bool {
        self.interim_task
            .as_ref()
            .is_some_and(TrackedTask::is_ready)
    }

    #[cfg(test)]
    pub(super) const fn canceled_join_count(&self) -> usize {
        self.canceled_tasks.len()
    }

    /// Records a failed accurate pass before the commit, for tests.
    #[cfg(test)]
    pub(super) fn record_pending_failure(
        &mut self,
        failure: crate::take::TakeFailure,
    ) -> Result<(), SessionError> {
        let input = self.input.as_mut().ok_or(SessionError::NoInput)?;
        input.record_pending_failure(failure);
        Ok(())
    }

    /// Waits for every cancelled interim pass, for tests.
    #[cfg(test)]
    pub(super) async fn join_canceled(&mut self) -> Result<(), SessionError> {
        while !self.canceled_tasks.is_empty() {
            let mut task = self.canceled_tasks.remove(0);
            let result = task.handle_mut().await;
            self.record_canceled_result(&result);
        }
        self.take_canceled_failure()
    }

    /// Forgets the cancelled interim passes that have ended.
    pub(super) async fn reap_canceled(&mut self) -> Result<(), SessionError> {
        let mut idx = 0;
        while idx < self.canceled_tasks.len() {
            if self.canceled_tasks[idx].is_ready() {
                let mut task = self.canceled_tasks.remove(idx);
                let result = task.handle_mut().await;
                self.record_canceled_result(&result);
            } else {
                idx += 1;
            }
        }
        self.take_canceled_failure()
    }

    fn record_canceled_result(
        &mut self,
        result: &Result<InterimTaskOutput, tokio::task::JoinError>,
    ) {
        if result.as_ref().is_err_and(|error| !error.is_cancelled()) {
            self.canceled_task_failed = true;
        }
    }

    fn take_canceled_failure(&mut self) -> Result<(), SessionError> {
        if std::mem::take(&mut self.canceled_task_failed) {
            Err(SessionError::CanceledTaskFailed)
        } else {
            Ok(())
        }
    }

    fn invalidate_epoch(&mut self) {
        self.next_epoch = self.next_epoch.wrapping_add(1);
        self.current_epoch = None;
    }
}

/// Appends `payload` to `input`, or opens one as `opening` says; gives the
/// input back with the result.
fn append_to(
    input: Option<UncommittedInput>,
    opening: Opening,
    payload: &str,
) -> (Option<UncommittedInput>, Result<(), SessionError>) {
    match (input, opening) {
        (Some(mut input), _) => {
            let result = input.append_base64(payload);
            (Some(input), result)
        }
        (None, Some((item_id, snapshot, engine, completions))) => {
            match UncommittedInput::first_append(
                item_id,
                snapshot,
                engine,
                payload,
                Some(completions),
            ) {
                Ok(input) => (Some(input), Ok(())),
                Err(error) => (None, Err(error)),
            }
        }
        (None, None) => (None, Err(SessionError::NoInput)),
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut interim = Vec::with_capacity(self.canceled_tasks.len() + 1);
        interim.extend(self.interim_task.take().map(TrackedTask::into_handle));
        interim.extend(self.canceled_tasks.drain(..).map(TrackedTask::into_handle));
        let finals = self
            .committed
            .values_mut()
            .filter_map(CommittedItem::take_finalization)
            .collect();
        if let Some(mut registration) = self.registration.take() {
            registration.retire(interim, finals);
        }
    }
}

use crate::engine::DecodeMode;
use crate::engine::DecodeRequest;
use crate::engine::EnginePolicy;
use crate::engine::SpeechError;

use crate::realtime::CommitReceipt;
use crate::realtime::ItemFailure;
use crate::realtime::ItemResult;
use crate::realtime::wire::ServerEvent;
use crate::take::FinalizedRange;
use crate::take::InterimSnapshot;
use crate::take::token_spans;
/// Trailing agreed words a plain client receives only once later agreement
/// extends past them or the input commits, because an aligned final rewrite
/// can still revise them.
const STANDARD_HOLD_BACK_WORDS: usize = 2;

impl Session {
    pub(in crate::realtime) fn created_event(&mut self) -> ServerEvent {
        ServerEvent::session_created(self.ids.event(), self.effective.clone())
    }

    pub(in crate::realtime) fn updated_event(&mut self) -> ServerEvent {
        ServerEvent::session_updated(self.ids.event(), self.effective.clone())
    }

    pub(in crate::realtime) fn cleared_event(&mut self) -> ServerEvent {
        ServerEvent::input_cleared(self.ids.event())
    }

    pub(in crate::realtime) fn next_event_id(&mut self) -> String {
        self.ids.event()
    }

    /// Logs once, at error level, that the Gateway ended this session. The
    /// fields are ids, the error code and sample ranges; the line carries
    /// no transcript text and no audio.
    pub(in crate::realtime) fn log_end(&self, code: &str, error: &SessionError) {
        let retained = self
            .input
            .as_ref()
            .map(|input| input.take().retained_range());
        tracing::error!(
            %error,
            code,
            item_id = self.input.as_ref().map_or("none", UncommittedInput::item_id),
            committed_items = ?self.committed.keys().collect::<Vec<_>>(),
            retained_start = retained.as_ref().map(|range| range.start),
            retained_end = retained.as_ref().map(|range| range.end),
            last_interim_end = self.last_interim_end,
            "the gateway ended a realtime session"
        );
    }

    /// Starts an interim pass over the latest window, unless one is in
    /// flight (the pass that reaps it catches up) or the window holds no
    /// new speech.
    pub(in crate::realtime) fn schedule_interim(&mut self) -> Result<(), SessionError> {
        if self.interim_task.is_some() {
            self.missed_interim_tick = true;
            return Ok(());
        }
        // A commit or clear retires the task without a catch-up, so the next
        // attempt that finds none in flight retires the flag.
        self.missed_interim_tick = false;
        let Some(input) = self.input.as_ref() else {
            return Ok(());
        };
        let window = match input.take().interim_window(self.engine.window_samples()) {
            Ok(window) => window,
            Err(SessionError::BufferTooLong { .. }) => {
                // The window's copy does not fit the 30-second limit. The
                // next tick tries again, and a commit still transcribes.
                tracing::debug!(
                    item_id = %input.item_id(),
                    "skipped an interim tick: the PCM budget cannot hold the caption window"
                );
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if window.samples.len() < EnginePolicy::MIN_WINDOW_SAMPLES
            || self.last_interim_end.is_some_and(|end| window.end <= end)
        {
            return Ok(());
        }
        let engine = self.engine.clone();
        let item_id = input.item_id().to_owned();
        let guidance = input.take().guidance().to_vec();
        let finalized = input.take().finalized();
        let epoch = self.begin_interim()?;
        self.last_interim_end = Some(window.end);
        let (samples, samples_owner) = window.samples.into_decode();
        self.interim_task = Some(TrackedTask::spawn(&self.completions, async move {
            let request = DecodeRequest::new(DecodeMode::Interim, samples, guidance, finalized)
                .with_lifetime_guard(samples_owner);
            let transcript = engine.decode(request).await;
            InterimTaskOutput::Decode {
                epoch,
                item_id,
                segment_start: window.segment_start,
                audio_start: window.start,
                audio_end: window.end,
                transcript,
            }
        }));
        Ok(())
    }

    /// Schedules the interim pass a tick skipped while the pass this
    /// completion reaped was in flight.
    pub(in crate::realtime) fn catch_up_interim(&mut self) -> Result<(), SessionError> {
        if self.missed_interim_tick {
            self.schedule_interim()
        } else {
            Ok(())
        }
    }

    pub(in crate::realtime) fn accept_scheduled_interim(
        &mut self,
        output: InterimTaskOutput,
    ) -> Result<Option<ServerEvent>, SessionError> {
        let (epoch, item_id, segment_start, audio_start, audio_end, transcript) = match output {
            InterimTaskOutput::Decode {
                epoch,
                item_id,
                segment_start,
                audio_start,
                audio_end,
                transcript,
            } => (
                epoch,
                item_id,
                segment_start,
                audio_start,
                audio_end,
                transcript,
            ),
            #[cfg(test)]
            InterimTaskOutput::Fixture(..) => return Ok(None),
        };
        if self.current_epoch != Some(epoch) {
            return Ok(None);
        }
        let input = self.input.as_ref().ok_or(SessionError::NoInput)?;
        if input.item_id() != item_id {
            return Ok(None);
        }
        let transcript = match transcript {
            Ok(transcript) => transcript,
            Err(SpeechError::Overloaded) => {
                tracing::debug!(
                    item_id = %item_id,
                    audio_start_ms = sample_millis(audio_start),
                    audio_end_ms = sample_millis(audio_end),
                    "skipped an interim tick: the transcription worker queue is full"
                );
                // The full queue never decoded this window, so the next
                // tick may submit it again.
                self.last_interim_end = None;
                return Ok(None);
            }
            Err(error) => return Err(SessionError::Inference(error)),
        };
        if transcript.text().is_empty() {
            return Ok(None);
        }
        let Some((snapshot, finalized)) = input.take().next_window_snapshot(
            transcript.text(),
            transcript.word_ends(),
            segment_start,
            audio_start,
            audio_end,
        ) else {
            return Ok(None);
        };
        self.take_update(item_id, snapshot, finalized, Some((audio_start, audio_end)))
    }

    /// The update for final outcomes that landed since the take's last
    /// update, so finalized text reaches the client while interim passes
    /// are skipped as silent, come back empty, or are rejected.
    pub(in crate::realtime) fn finalized_update(
        &mut self,
    ) -> Result<Option<ServerEvent>, SessionError> {
        let Some(input) = self.input.as_ref() else {
            return Ok(None);
        };
        let Some((snapshot, finalized)) = input.take().refreshed_snapshot(self.shown_finalized_seq)
        else {
            return Ok(None);
        };
        let item_id = input.item_id().to_owned();
        self.take_update(item_id, snapshot, finalized, None)
    }

    /// Emits `snapshot` as a hypothesis, or as a plain client's delta.
    /// `window` is the interim window decoded for it; a hypothesis equal to
    /// the last one keeps its revision and is sent again for a new window.
    /// An update without one reports the empty span at the latest window's
    /// end and is sent only when it changes the hypothesis; before any
    /// hypothesis, an empty snapshot counts as unchanged.
    fn take_update(
        &mut self,
        item_id: String,
        snapshot: InterimSnapshot,
        finalized: FinalizedRange,
        window: Option<(u64, u64)>,
    ) -> Result<Option<ServerEvent>, SessionError> {
        self.shown_finalized_seq = finalized.seq;
        if let Some((_, end)) = window {
            self.hypothesis_window_end = end;
        }
        let input = self.input.as_ref().ok_or(SessionError::NoInput)?;
        if !input.snapshot().include_hypothesis() {
            return Ok(self.standard_delta(item_id, snapshot));
        }
        let changed = self
            .last_hypothesis
            .as_ref()
            .map_or(!snapshot.is_empty(), |last| last != &snapshot);
        if changed {
            self.hypothesis_revision = self.hypothesis_revision.saturating_add(1);
            self.last_hypothesis = Some(snapshot.clone());
        } else if window.is_none() || self.last_hypothesis.is_none() {
            return Ok(None);
        }
        let end = self.hypothesis_window_end;
        let (audio_start, audio_end) = window.unwrap_or((end, end));
        Ok(Some(ServerEvent::hypothesis(
            self.ids.event(),
            item_id,
            self.hypothesis_revision,
            snapshot,
            sample_millis(audio_start),
            sample_millis(audio_end),
        )))
    }

    fn standard_delta(
        &mut self,
        item_id: String,
        snapshot: InterimSnapshot,
    ) -> Option<ServerEvent> {
        let (_, finalized, agreed, _) = snapshot.into_parts();
        let stable_agreed_end = token_spans(&agreed)
            .into_iter()
            .rev()
            .nth(STANDARD_HOLD_BACK_WORDS)
            .map_or(0, |(_, _, end)| end);
        let stable_len = finalized.len() + stable_agreed_end;
        self.standard_interim_committed = finalized + &agreed;
        let delta = self
            .standard_interim_committed
            .get(..stable_len)?
            .strip_prefix(self.standard_interim_sent.as_str())
            .filter(|delta| !delta.is_empty())?
            .to_owned();
        self.standard_interim_sent.push_str(&delta);
        Some(ServerEvent::transcription_delta(
            self.ids.event(),
            item_id,
            delta,
        ))
    }

    /// The rest of a plain client's text at commit; the next input starts
    /// its hypotheses again at revision one.
    pub(in crate::realtime) fn take_pending_interim(
        &mut self,
        item_id: &str,
    ) -> Option<ServerEvent> {
        self.hypothesis_revision = 0;
        self.last_hypothesis = None;
        self.shown_finalized_seq = 0;
        self.hypothesis_window_end = 0;
        let sent = std::mem::take(&mut self.standard_interim_sent);
        let committed = std::mem::take(&mut self.standard_interim_committed);
        let rest = committed
            .strip_prefix(sent.as_str())
            .filter(|rest| !rest.is_empty())?;
        Some(ServerEvent::transcription_delta(
            self.ids.event(),
            item_id.to_owned(),
            rest.to_owned(),
        ))
    }

    pub(in crate::realtime) fn committed_events(
        &mut self,
        receipt: &CommitReceipt,
    ) -> [ServerEvent; 2] {
        ServerEvent::committed(
            self.ids.event(),
            self.ids.event(),
            receipt.item_id.clone(),
            receipt.previous_item_id.clone(),
        )
    }

    /// The events of the results held: each item's text, or S-23.10's
    /// fixed failure (its cause goes to the log).
    pub(in crate::realtime) fn drain_events(&mut self) -> Vec<ServerEvent> {
        self.drain_results()
            .into_iter()
            .map(|result| self.item_event(result))
            .collect()
    }

    fn item_event(&mut self, result: ItemResult) -> ServerEvent {
        let event_id = self.ids.event();
        match result {
            ItemResult::Completed {
                item_id,
                transcript,
                seconds,
            } => ServerEvent::transcription_completed(event_id, item_id, transcript, seconds),
            ItemResult::Failed { item_id, failure } => {
                let (ItemFailure::Precommit(cause) | ItemFailure::Transcription(cause)) = &failure;
                tracing::warn!(%item_id, %cause, "a live transcription item failed");
                match failure {
                    ItemFailure::Precommit(_) => ServerEvent::precommit_failed(event_id, item_id),
                    ItemFailure::Transcription(_) => {
                        ServerEvent::transcription_failed(event_id, item_id)
                    }
                }
            }
        }
    }

    /// Holds the results of the items whose completion has finished and
    /// gives their events.
    pub(in crate::realtime) async fn finish_ready(
        &mut self,
    ) -> Result<Vec<ServerEvent>, SessionError> {
        let ready = self
            .committed
            .values()
            .filter(|item| item.finalization_finished())
            .map(|item| item.id().to_owned())
            .collect::<Vec<_>>();
        for item_id in ready {
            self.finish_finalization(&item_id).await?;
        }
        Ok(self.drain_events())
    }
}

/// `samples` at 16 kHz in whole milliseconds.
pub(in crate::realtime) fn sample_millis(samples: u64) -> u64 {
    let millis = u128::from(samples) * 1_000 / EnginePolicy::SAMPLE_RATE as u128;
    u64::try_from(millis).unwrap_or(u64::MAX)
}

impl Session {
    /// Commits the input (`input_audio_buffer.commit`). A refused commit
    /// leaves the input as it was, to commit again.
    pub(in crate::realtime) fn commit(&mut self) -> Result<CommitReceipt, SessionError> {
        let input = self.input.as_ref().ok_or(SessionError::NoInput)?;
        input.validate_commit()?;
        let item_id = input.item_id().to_owned();
        if self.committed.len() == MAX_COMMITTED_ITEMS {
            return Err(SessionError::CommittedItemsAtCapacity);
        }
        self.retire_interim()?;
        let Some(input) = self.input.take() else {
            return Err(SessionError::NoInput);
        };
        let sealed = match input.seal() {
            Ok(sealed) => sealed,
            Err(failure) => {
                let (input, error) = *failure;
                self.input = Some(input);
                return Err(error);
            }
        };
        self.results.reserve_item(&item_id);
        let previous_item_id = self.previous_item_id.replace(item_id.clone());
        let (mut item, pending_failure) =
            CommittedItem::from_sealed(sealed, previous_item_id, &self.completions);
        let receipt = item.receipt();
        if let Some(failure) = pending_failure
            && let Some(terminal) = item.failed(ItemFailure::Precommit(failure.to_string()))
        {
            self.results.set_terminal(terminal)?;
        }
        self.committed.insert(item_id, item);
        Ok(receipt)
    }

    #[cfg(test)]
    pub(in crate::realtime) fn committed_count(&self) -> usize {
        self.committed.len()
    }

    #[cfg(test)]
    pub(in crate::realtime) fn finalizing_count(&self) -> usize {
        self.committed
            .values()
            .filter(|item| item.is_finalizing())
            .count()
    }

    #[cfg(test)]
    pub(in crate::realtime) fn committed_prompt_and_guidance(
        &self,
        item_id: &str,
    ) -> Option<(&str, &[String])> {
        self.committed
            .get(item_id)
            .map(|item| (item.snapshot().prompt(), item.take().guidance()))
    }

    /// Ends an item with `transcript`, for tests.
    #[cfg(test)]
    pub(in crate::realtime) fn finalize_completed(
        &mut self,
        item_id: &str,
        transcript: String,
    ) -> Result<(), SessionError> {
        let item = self
            .committed
            .get_mut(item_id)
            .ok_or(SessionError::MailboxUnknownItem)?;
        let terminal = item
            .completed(transcript)
            .ok_or(SessionError::MailboxTerminalAlreadySet)?;
        self.results.set_terminal(terminal)?;
        Ok(())
    }

    /// Ends an item as failed, for tests.
    #[cfg(test)]
    pub(in crate::realtime) fn finalize_failed(
        &mut self,
        item_id: &str,
        message: String,
    ) -> Result<(), SessionError> {
        let item = self
            .committed
            .get_mut(item_id)
            .ok_or(SessionError::MailboxUnknownItem)?;
        let terminal = item
            .failed(ItemFailure::Transcription(message))
            .ok_or(SessionError::MailboxTerminalAlreadySet)?;
        self.results.set_terminal(terminal)?;
        Ok(())
    }

    /// Awaits the item `item_id`'s completion and holds its result.
    pub(in crate::realtime) async fn finish_finalization(
        &mut self,
        item_id: &str,
    ) -> Result<(), SessionError> {
        let item = self
            .committed
            .get_mut(item_id)
            .ok_or(SessionError::MailboxUnknownItem)?;
        let terminal = item.finish_finalization().await?;
        self.results.set_terminal(terminal)?;
        Ok(())
    }

    /// The results held, oldest first; their items are done.
    pub(in crate::realtime) fn drain_results(&mut self) -> Vec<ItemResult> {
        let results = self.results.drain();
        for result in &results {
            self.committed.remove(result.item_id());
        }
        results
    }
}

use std::collections::HashMap;
use std::sync::Arc;

use crate::engine::DecodeOutput;

use crate::realtime::Registration;

use crate::realtime::ResultMailbox;
use crate::realtime::wire::EffectiveSession;
use crate::realtime::wire::IdGenerator;
/// Cancelled interim passes a session waits for before it refuses a
/// `clear` or `commit` with `audio_queue_lag` (Vinnie's measure,
/// decision 625, question 5).
pub(crate) const CANCELLED_PASS_CAPACITY: usize = 8;
/// Committed items finishing at once.
pub(crate) const MAX_COMMITTED_ITEMS: usize = 4;

pub(crate) type InterimTask = TrackedTask<InterimTaskOutput>;

/// Which input an interim pass belongs to: a clear or commit moves on, so
/// a late result is dropped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::realtime) struct InterimEpoch(pub(crate) u64);

#[derive(Debug)]
pub(in crate::realtime) enum InterimTaskOutput {
    /// A test's own interim text.
    #[cfg(test)]
    Fixture(InterimEpoch, String),
    /// A scheduled interim pass over `audio_start..audio_end`.
    Decode {
        epoch: InterimEpoch,
        item_id: String,
        segment_start: u64,
        audio_start: u64,
        audio_end: u64,
        transcript: Result<DecodeOutput, SpeechError>,
    },
}

pub(crate) use crate::error::SessionError;

/// Transport-agnostic OpenAI Realtime transcription session state machine;
/// all fields are private.
#[derive(Debug)]
pub struct Session {
    registration: Option<Registration>,
    engine: Lease,
    completions: Arc<tokio::sync::Notify>,
    ids: IdGenerator,
    effective: EffectiveSession,
    input: Option<UncommittedInput>,
    current_epoch: Option<InterimEpoch>,
    next_epoch: u64,
    interim_task: Option<InterimTask>,
    missed_interim_tick: bool,
    last_interim_end: Option<u64>,
    canceled_tasks: Vec<InterimTask>,
    canceled_task_failed: bool,
    committed: HashMap<String, CommittedItem>,
    previous_item_id: Option<String>,
    standard_interim_sent: String,
    standard_interim_committed: String,
    hypothesis_revision: u64,
    last_hypothesis: Option<InterimSnapshot>,
    shown_finalized_seq: u64,
    hypothesis_window_end: u64,
    results: ResultMailbox,
}

impl Session {
    /// Creates a new [`Session`] holding `registration` on `engine`.
    #[must_use]
    pub fn new(registration: Registration, engine: Lease) -> Self {
        let mut ids = IdGenerator::default();
        let effective = EffectiveSession::new(ids.session());
        Self {
            registration: Some(registration),
            engine,
            completions: Arc::new(tokio::sync::Notify::new()),
            ids,
            effective,
            input: None,
            current_epoch: None,
            next_epoch: 1,
            interim_task: None,
            missed_interim_tick: false,
            last_interim_end: None,
            canceled_tasks: Vec::with_capacity(CANCELLED_PASS_CAPACITY),
            canceled_task_failed: false,
            committed: HashMap::with_capacity(MAX_COMMITTED_ITEMS),
            previous_item_id: None,
            standard_interim_sent: String::new(),
            standard_interim_committed: String::new(),
            hypothesis_revision: 0,
            last_hypothesis: None,
            shown_finalized_seq: 0,
            hypothesis_window_end: 0,
            results: ResultMailbox::default(),
        }
    }

    /// Returns the initial `session.created` server event.
    pub fn initial_event(&mut self) -> OutgoingEvent {
        OutgoingEvent::from_typed(self.created_event())
    }

    /// Configured interval between scheduled interim transcription passes.
    #[must_use]
    pub fn interval(&self) -> std::time::Duration {
        self.engine.interval()
    }

    /// Resolves when the Gateway begins shutting down, returning the `1001`
    /// Going Away [`CloseReason`].
    pub async fn cancelled(&self) -> CloseReason {
        self.engine.cancelled().await;
        CloseReason::away()
    }

    /// Resolves whenever a background interim, pre-commit segment, or committed
    /// item finalization task finishes (replacing fixed-interval polling).
    pub async fn completed(&self) {
        self.completions.notified().await;
    }

    /// Collects all server events ready from completed background passes.
    ///
    /// # Errors
    /// Returns [`CloseReason`] (`1011` + `internal_error` event) when an
    /// unrecoverable failure terminates the session.
    pub async fn collect_completions(&mut self) -> Result<Vec<OutgoingEvent>, CloseReason> {
        let mut out = Vec::new();
        if let Err(error) = self.reap_canceled().await {
            out.push(self.error_outgoing(session_error(&error, None)));
        }
        if self.interim_finished() {
            match self.finish_interim().await {
                Ok(Some(event)) => out.push(OutgoingEvent::from_typed(event)),
                Ok(None) => {}
                Err(error) => out.push(self.error_outgoing(session_error(&error, None))),
            }
            if let Err(error) = self.catch_up_interim() {
                return Err(self.fatal_close_with(out, &error));
            }
        }
        match self.finalized_update() {
            Ok(Some(event)) => out.push(OutgoingEvent::from_typed(event)),
            Ok(None) => {}
            Err(error) => out.push(self.error_outgoing(session_error(&error, None))),
        }
        match self.finish_ready().await {
            Ok(events) => out.extend(events.into_iter().map(OutgoingEvent::from_typed)),
            Err(error) => return Err(self.fatal_close_with(out, &error)),
        }
        Ok(out)
    }

    /// Schedules an interim pass on its periodic tick.
    ///
    /// # Errors
    /// Returns [`CloseReason`] (`1011` + `internal_error` event) if scheduling
    /// fails unrecoverably.
    pub fn tick_interim(&mut self) -> Result<(), CloseReason> {
        self.schedule_interim()
            .map_err(|error| self.fatal_close(&error))
    }

    /// Parses and executes a client JSON text frame, returning zero or more
    /// server events to send back.
    ///
    /// # Errors
    /// Returns [`CloseReason`] (`1011` + `internal_error` event) if the append
    /// worker task panicked (`decision 625`).
    pub async fn handle_text(&mut self, text: &str) -> Result<Vec<OutgoingEvent>, CloseReason> {
        let event = match crate::realtime::wire::parse(text) {
            Ok(event) => event,
            Err(error) => return Ok(vec![self.error_outgoing(error)]),
        };
        let mut prefix = Vec::new();
        if matches!(
            event,
            ClientEvent::Clear { .. } | ClientEvent::Commit { .. }
        ) && let Err(error) = self.reap_canceled().await
        {
            prefix.push(self.error_outgoing(session_error(&error, None)));
        }
        let result = match event {
            ClientEvent::SessionUpdate { patch, .. } => {
                self.update(patch);
                Ok(vec![self.updated_event()])
            }
            ClientEvent::Append { event_id, audio } => match self.append(audio).await {
                Ok(()) => Ok(Vec::new()),
                Err(error @ SessionError::AppendTaskFailed) => {
                    return Err(self.fatal_close_with(prefix, &error));
                }
                Err(error) => Err(session_error(&error, event_id)),
            },
            ClientEvent::Clear { event_id } => self
                .clear()
                .map(|()| vec![self.cleared_event()])
                .map_err(|error| session_error(&error, event_id)),
            ClientEvent::Commit { event_id } => self
                .commit_outgoing()
                .await
                .map_err(|error| session_error(&error, event_id)),
        };
        match result {
            Ok(events) => {
                prefix.extend(events.into_iter().map(OutgoingEvent::from_typed));
                Ok(prefix)
            }
            Err(error) => {
                prefix.push(self.error_outgoing(error));
                Ok(prefix)
            }
        }
    }

    /// Produces the `invalid_frame` `error` event returned when a client sends
    /// a binary WebSocket frame instead of JSON text.
    pub fn invalid_binary_frame_event(&mut self) -> OutgoingEvent {
        let error = ClientError::request(
            "invalid_frame",
            "Realtime client events must be JSON text",
            None,
            None,
        );
        self.error_outgoing(error)
    }

    async fn commit_outgoing(&mut self) -> Result<Vec<ServerEvent>, SessionError> {
        let ready_interim = if self.interim_finished() {
            self.finish_interim().await?
        } else {
            None
        };
        let receipt = self.commit()?;
        let mut events = ready_interim.into_iter().collect::<Vec<_>>();
        events.extend(self.committed_events(&receipt));
        events.extend(self.take_pending_interim(&receipt.item_id));
        events.extend(self.drain_events());
        Ok(events)
    }

    fn error_outgoing(&mut self, error: ClientError) -> OutgoingEvent {
        let event_id = self.next_event_id();
        OutgoingEvent::from_error(error, &event_id)
    }

    fn fatal_close(&mut self, error: &SessionError) -> CloseReason {
        self.fatal_close_with(Vec::new(), error)
    }

    fn fatal_close_with(
        &mut self,
        mut events: Vec<OutgoingEvent>,
        error: &SessionError,
    ) -> CloseReason {
        self.log_end("internal_error", error);
        events.push(self.error_outgoing(ClientError::internal(None)));
        CloseReason::internal(events)
    }
}

#[cfg(test)]
#[path = "session-fixture-tests.rs"]
pub(crate) mod fixture;

#[cfg(test)]
#[path = "session-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "session-forced-tests.rs"]
mod forced;

#[cfg(test)]
#[path = "session-events-tests.rs"]
mod events_tests;

#[cfg(test)]
#[path = "session-items-tests.rs"]
mod items_tests;
