//! Periodic `llama-server` `/metrics` and `/slots` throughput logger.

use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

pub(crate) const FAILING_LINE: &str = "model speed: reading /metrics keeps failing, still trying";
const CALL_LIMIT: Duration = Duration::from_secs(3);
const FAILURES: u32 = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Metrics {
    pub(crate) predicted: f64,
    pub(crate) prompt: f64,
    pub(crate) decode: f64,
    pub(crate) processing: f64,
    pub(crate) deferred: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reading {
    pub(crate) at: Instant,
    pub(crate) metrics: Metrics,
    pub(crate) slots: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Note {
    Speed(String),
    KeepsFailing,
}

pub(crate) fn read_metrics(text: &str) -> Option<Metrics> {
    let mut metrics = Metrics::default();
    let mut any = false;
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("llamacpp:") else {
            continue;
        };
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

fn per_second(before: f64, after: f64, seconds: f64) -> Option<f64> {
    (after > before).then(|| (after - before) / seconds)
}

fn whole(value: f64) -> u64 {
    if value.is_finite() && value > 0.0 {
        format!("{value:.0}").parse().unwrap_or(0)
    } else {
        0
    }
}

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

struct Known {
    server: (u16, String),
    last: Option<Reading>,
    failures: u32,
}

#[derive(Default)]
pub(crate) struct Tracker(HashMap<String, Known>);

impl fmt::Debug for Known {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

    fn keep(&mut self, names: &[&str]) {
        self.0.retain(|name, _| names.contains(&name.as_str()));
    }
}

pub(crate) type Servers = Arc<dyn Fn() -> Vec<(String, u16, String)> + Send + Sync>;

/// Live-updatable `stats_interval_seconds` handle (`0` = disabled); all fields
/// are private.
#[derive(Debug)]
pub struct Speed(watch::Sender<u64>);

impl Speed {
    /// Creates a [`Speed`] handle initialized to `seconds` (`0` = off).
    #[must_use]
    pub fn new(seconds: u64) -> Self {
        Self(watch::Sender::new(seconds))
    }

    /// Updates the polling interval immediately.
    pub fn set(&self, seconds: u64) {
        self.0.send_if_modified(|now| {
            let changed = *now != seconds;
            *now = seconds;
            changed
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn seconds(&self) -> u64 {
        *self.0.borrow()
    }

    /// Spawns the background speed-polling task until `stop_rx` signals `true`.
    pub fn start_with(
        &self,
        servers: impl Fn() -> Vec<(String, u16, String)> + Send + Sync + 'static,
        stop_rx: watch::Receiver<bool>,
    ) {
        let interval = self.0.subscribe();
        tokio::spawn(run(interval, Arc::new(servers), stop_rx));
    }
}

async fn wait_stopped(stop_rx: &mut watch::Receiver<bool>) {
    if *stop_rx.borrow_and_update() {
        return;
    }
    while stop_rx.changed().await.is_ok() {
        if *stop_rx.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

async fn run(
    mut interval: watch::Receiver<u64>,
    servers: Servers,
    mut stop_rx: watch::Receiver<bool>,
) {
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
            tracker = Tracker::default();
            tokio::select! {
                changed = interval.changed() => if changed.is_err() { return },
                () = wait_stopped(&mut stop_rx) => return,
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
            () = wait_stopped(&mut stop_rx) => return,
        }
        tick(&client, &servers(), &mut tracker).await;
    }
}

pub(crate) fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(CALL_LIMIT)
        .build()
        .map_err(|error| format!("cannot make an HTTP client ({error})"))
}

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
