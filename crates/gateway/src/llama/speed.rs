//! Speed lines in the log (S-21.25). Every `[local] stats_interval_seconds`
//! seconds (0 = off; an apply changes it at once, S-2.23), each running
//! llama.cpp model server is asked for its `GET /metrics` with its own key,
//! and, while a request runs there, its `GET /slots`, each within 3 seconds.
//! Two readings of the same model server (the first after a load writes
//! nothing) give one information line, `model_speed model=<name> ...`, in
//! the Gateway's log; nothing when nothing moved. After three failed
//! readings in a row a debug line says so, once. The readings go straight
//! to the model server: they are not requests, so the request monitor never
//! records them, and they never mark a model in use or hold up a request.

use crate::startup::stop::Stop;
use std::collections::HashMap;
use std::fmt;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::watch;
/// The debug line after three failed readings in a row (S-21.25's words).
pub(crate) const FAILING_LINE: &str = "model speed: reading /metrics keeps failing, still trying";

/// How long one `/metrics` or `/slots` call may take (S-21.25).
const CALL_LIMIT: Duration = Duration::from_secs(3);

/// How many failed readings in a row make the debug line.
const FAILURES: u32 = 3;

/// What `/metrics` says: the `llamacpp:` values S-21.25 reads.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Metrics {
    /// `tokens_predicted_total`.
    pub(crate) predicted: f64,
    /// `prompt_tokens_total`.
    pub(crate) prompt: f64,
    /// `n_decode_total`.
    pub(crate) decode: f64,
    /// `requests_processing`.
    pub(crate) processing: f64,
    /// `requests_deferred`.
    pub(crate) deferred: f64,
}

/// One reading of a model server.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reading {
    /// When it was taken.
    pub(crate) at: Instant,
    /// Its `/metrics`.
    pub(crate) metrics: Metrics,
    /// The tokens decoded by the slots at work (`/slots`): 0 when nothing
    /// runs, `None` when `/slots` could not be read.
    pub(crate) slots: Option<u64>,
}

/// What a reading gives to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Note {
    /// The speed line.
    Speed(String),
    /// [`FAILING_LINE`].
    KeepsFailing,
}

/// The `llamacpp:<name> <value>` lines of `text` (labels in braces
/// ignored; a value left out is 0; a line that cannot be read is skipped);
/// `None` when it has no such line that can be read.
pub(crate) fn read_metrics(text: &str) -> Option<Metrics> {
    let mut metrics = Metrics::default();
    let mut any = false;
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("llamacpp:") else {
            continue;
        };
        // A line that cannot be read is skipped, not the whole reading.
        let Some((name, value)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        let name = name.split('{').next().unwrap_or(name);
        let Ok(value) = value.trim().parse::<f64>() else {
            continue;
        };
        let place = match name {
            "tokens_predicted_total" => &mut metrics.predicted,
            "prompt_tokens_total" => &mut metrics.prompt,
            "n_decode_total" => &mut metrics.decode,
            "requests_processing" => &mut metrics.processing,
            "requests_deferred" => &mut metrics.deferred,
            _ => {
                any = true;
                continue;
            }
        };
        *place = value;
        any = true;
    }
    any.then_some(metrics)
}

/// The sum of `next_token[0].n_decoded` over the slots of `/slots`'s body
/// `bytes` with `is_processing` true; `None` when it is not a list.
pub(crate) fn slots_decoded(bytes: &[u8]) -> Option<u64> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let slots = value.as_array()?;
    Some(
        slots
            .iter()
            .filter(|slot| slot["is_processing"].as_bool() == Some(true))
            .filter_map(|slot| slot["next_token"][0]["n_decoded"].as_u64())
            .fold(0, u64::saturating_add),
    )
}

/// How much `after` grew from `before` per second over `seconds`; `None`
/// when it did not grow.
fn per_second(before: f64, after: f64, seconds: f64) -> Option<f64> {
    (after > before).then(|| (after - before) / seconds)
}

/// A gauge as a whole number.
fn whole(value: f64) -> u64 {
    if value.is_finite() && value > 0.0 {
        // Gauges are whole numbers written as floats.
        format!("{value:.0}").parse().unwrap_or(0)
    } else {
        0
    }
}

/// The `model_speed` line for model `name` from two readings of the same
/// model server; `None` when nothing was generated, no prompt was read,
/// nothing runs or waits and the decode count did not move.
pub(crate) fn speed_line(name: &str, before: &Reading, after: &Reading) -> Option<String> {
    let seconds = after.at.checked_duration_since(before.at)?.as_secs_f64();
    if seconds <= 0.0 {
        return None;
    }
    let (old, new) = (&before.metrics, &after.metrics);
    #[expect(
        clippy::cast_precision_loss,
        reason = "token counts stay far below 2^52"
    )]
    let from_slots = match (before.slots, after.slots) {
        (Some(was), Some(now)) => per_second(was as f64, now as f64, seconds),
        _ => None,
    };
    let generated = from_slots.or_else(|| per_second(old.predicted, new.predicted, seconds));
    let prompt = per_second(old.prompt, new.prompt, seconds);
    let decode = per_second(old.decode, new.decode, seconds).unwrap_or(0.0);
    let (running, waiting) = (whole(new.processing), whole(new.deferred));
    if generated.is_none() && prompt.is_none() && running == 0 && waiting == 0 && decode <= 0.0 {
        return None;
    }
    let mut line = format!("model_speed model={name} ");
    if let Some(generated) = generated {
        let _ = write!(line, "generated_tokens_per_second={generated:.1} ");
    }
    if let Some(prompt) = prompt {
        let _ = write!(line, "prompt_tokens_per_second={prompt:.1} ");
    }
    let _ = write!(
        line,
        "running={running} waiting={waiting} decode_calls_per_second={decode:.1}"
    );
    Some(line)
}

/// What is known of one model's model server.
struct Known {
    /// Its port and key: another means another model server.
    server: (u16, String),
    /// Its last good reading.
    last: Option<Reading>,
    /// Its failed readings in a row.
    failures: u32,
}

/// The last reading of each model's model server.
#[derive(Default)]
pub(crate) struct Tracker(HashMap<String, Known>);

impl fmt::Debug for Known {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The model server's key is never shown (S-3.15).
        f.debug_struct("Known")
            .field("port", &self.server.0)
            .field("key", &"<redacted>")
            .field("last", &self.last)
            .field("failures", &self.failures)
            .finish()
    }
}

impl fmt::Debug for Tracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.0.iter()).finish()
    }
}

impl Tracker {
    /// Takes `got`, a reading of model `name`'s model server `server` (its
    /// port and key), or `None` when it failed; what to write.
    pub(crate) fn observe(
        &mut self,
        name: &str,
        server: (u16, &str),
        got: Option<Reading>,
    ) -> Option<Note> {
        let known = self.0.entry(name.to_owned()).or_insert_with(|| Known {
            server: (server.0, server.1.to_owned()),
            last: None,
            failures: 0,
        });
        if known.server.0 != server.0 || known.server.1 != server.1 {
            *known = Known {
                server: (server.0, server.1.to_owned()),
                last: None,
                failures: 0,
            };
        }
        let Some(reading) = got else {
            known.failures = known.failures.saturating_add(1);
            return (known.failures == FAILURES).then_some(Note::KeepsFailing);
        };
        known.failures = 0;
        let line = known
            .last
            .as_ref()
            .and_then(|last| speed_line(name, last, &reading));
        known.last = Some(reading);
        line.map(Note::Speed)
    }

    /// Forgets the models not in `names` (unloaded or stopped).
    fn keep(&mut self, names: &[&str]) {
        self.0.retain(|name, _| names.contains(&name.as_str()));
    }
}

/// The running llama.cpp model servers: each model's name, port and key.
pub(crate) type Servers = Arc<dyn Fn() -> Vec<(String, u16, String)> + Send + Sync>;

/// The speed lines' interval, `[local] stats_interval_seconds`, which an
/// apply changes at once.
#[derive(Debug)]
pub(crate) struct Speed(watch::Sender<u64>);

impl Speed {
    /// Every `seconds` (0 = off).
    pub(crate) fn new(seconds: u64) -> Self {
        Self(watch::Sender::new(seconds))
    }

    /// Changes the interval, at once (S-2.23).
    pub(crate) fn set(&self, seconds: u64) {
        self.0.send_if_modified(|now| {
            let changed = *now != seconds;
            *now = seconds;
            changed
        });
    }

    /// The interval now.
    #[cfg(test)]
    pub(crate) fn seconds(&self) -> u64 {
        *self.0.borrow()
    }

    /// Starts reading the model servers `servers` gives, on the running
    /// Tokio runtime, until `stop` is asked for.
    pub(crate) fn start_with(&self, servers: Servers, stop: Stop) {
        let interval = self.0.subscribe();
        tokio::spawn(run(interval, servers, stop));
    }

    /// Starts reading the ready local models' model servers (S-21.25).
    pub(crate) fn start(&self, models: &crate::llama::models::Models, stop: Stop) {
        let models = models.clone();
        self.start_with(
            Arc::new(move || {
                models
                    .running()
                    .into_iter()
                    .filter_map(|name| {
                        let upstream = models.find(&name)?.upstream?;
                        Some((name, upstream.port, upstream.key))
                    })
                    .collect()
            }),
            stop,
        );
    }
}

/// Reads every `interval` seconds until `stop`; a change of the interval
/// starts the wait again at once, and 0 waits for a change.
async fn run(mut interval: watch::Receiver<u64>, servers: Servers, stop: Stop) {
    let client = match client() {
        Ok(client) => client,
        Err(reason) => {
            tracing::warn!("model speed lines are off: {reason}");
            return;
        }
    };
    let mut tracker = Tracker::default();
    loop {
        let seconds = *interval.borrow_and_update();
        if seconds == 0 {
            // Off: the next reading after it is turned on writes nothing.
            tracker = Tracker::default();
            tokio::select! {
                changed = interval.changed() => if changed.is_err() { return },
                () = stop.requested() => return,
            }
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(seconds)) => {}
            changed = interval.changed() => {
                if changed.is_err() {
                    return;
                }
                continue;
            }
            () = stop.requested() => return,
        }
        tick(&client, &servers(), &mut tracker).await;
    }
}

/// A client for the model servers: no proxy, 3 seconds per call.
pub(crate) fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(CALL_LIMIT)
        .build()
        .map_err(|error| format!("cannot make an HTTP client ({error})"))
}

/// Reads each of `servers` once and writes what [`Tracker::observe`] gives.
pub(crate) async fn tick(
    client: &reqwest::Client,
    servers: &[(String, u16, String)],
    tracker: &mut Tracker,
) {
    let names: Vec<&str> = servers.iter().map(|(name, _, _)| name.as_str()).collect();
    tracker.keep(&names);
    for (name, port, key) in servers {
        let got = reading(client, *port, key).await.ok();
        match tracker.observe(name, (*port, key), got) {
            Some(Note::Speed(line)) => tracing::info!("{line}"),
            Some(Note::KeepsFailing) => tracing::debug!("{FAILING_LINE}"),
            None => {}
        }
    }
}

/// `GET /<path>` on the model server at `port` with its `key`: the body.
async fn ask(
    client: &reqwest::Client,
    port: u16,
    key: &str,
    path: &str,
) -> Result<Vec<u8>, String> {
    let answer = client
        .get(format!("http://127.0.0.1:{port}/{path}"))
        .bearer_auth(key)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !answer.status().is_success() {
        return Err(format!("it answered {}", answer.status().as_u16()));
    }
    let bytes = answer.bytes().await.map_err(|error| error.to_string())?;
    Ok(bytes.to_vec())
}

/// One reading: `/metrics`, then `/slots` while a request runs.
async fn reading(client: &reqwest::Client, port: u16, key: &str) -> Result<Reading, String> {
    let at = Instant::now();
    let body = ask(client, port, key, "metrics").await?;
    let metrics = read_metrics(&String::from_utf8_lossy(&body))
        .ok_or_else(|| "/metrics gave no llama.cpp values".to_owned())?;
    let slots = if metrics.processing > 0.0 {
        ask(client, port, key, "slots")
            .await
            .ok()
            .and_then(|bytes| slots_decoded(&bytes))
    } else {
        Some(0)
    };
    Ok(Reading { at, metrics, slots })
}

#[cfg(test)]
#[path = "speed-tests.rs"]
mod tests;
