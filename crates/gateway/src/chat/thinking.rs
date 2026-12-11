//! Switching thinking on a local chat: what the request asks (S-6.13) and
//! what the model server gets in `chat_template_kwargs` for its chat
//! template (S-6.15, read as S-6.14 says).
//!
//! The checks that refuse a bad `reasoning_effort` or `thinking` (S-6.12)
//! are not built yet: a value they would refuse is ignored here.

use crate::llama::template_check::Kind;
use crate::llama::template_check::LEVELS;
use crate::llama::template_check::Template;
use serde_json::Map;
use serde_json::Value;
use std::sync::Mutex;
use std::sync::PoisonError;
/// The efforts a request may ask for (S-6.12).
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The request's own thinking keys, taken out of `chat_template_kwargs`
/// before the template's are added (S-6.15).
const OWN_KEYS: [&str; 3] = ["enable_thinking", "reasoning_effort", "preserve_thinking"];

/// What a chat asks about thinking (S-6.13).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    /// On or off, as said by `chat_template_kwargs.enable_thinking` or
    /// `thinking.type`.
    pub(crate) said: Option<bool>,
    /// The effort, once a disagreeing one is dropped.
    pub(crate) effort: Option<String>,
    /// Keep earlier thinking (`chat_template_kwargs.preserve_thinking`).
    pub(crate) preserve: Option<bool>,
}

impl Asked {
    /// Reads `request` as S-6.13 says.
    pub(crate) fn read(request: &Map<String, Value>) -> Self {
        let kwargs = request
            .get("chat_template_kwargs")
            .and_then(Value::as_object);
        let from_kwargs = |key: &str| kwargs.and_then(|kwargs| kwargs.get(key));
        let said = from_kwargs("enable_thinking")
            .and_then(Value::as_bool)
            .or_else(|| {
                match request
                    .get("thinking")
                    .and_then(|thinking| thinking.get("type"))
                    .and_then(Value::as_str)
                {
                    Some("enabled") => Some(true),
                    Some("disabled") => Some(false),
                    _ => None,
                }
            });
        let effort = request
            .get("reasoning_effort")
            .and_then(Value::as_str)
            .filter(|effort| EFFORTS.contains(effort))
            .or_else(|| {
                from_kwargs("reasoning_effort")
                    .and_then(Value::as_str)
                    .filter(|effort| EFFORTS.contains(effort))
            })
            .map(str::to_owned);
        // On or off wins over an effort that disagrees.
        let effort = effort.filter(|effort| match said {
            Some(false) => effort == "none",
            Some(true) => effort != "none",
            None => true,
        });
        Self {
            said,
            effort,
            preserve: from_kwargs("preserve_thinking").and_then(Value::as_bool),
        }
    }

    /// On or off: as said, else decided by an effort (`none` is off).
    pub(crate) fn on(&self) -> Option<bool> {
        self.said
            .or_else(|| self.effort.as_deref().map(|effort| effort != "none"))
    }
}

/// The `chat_template_kwargs` the model server gets for `request`, given
/// its model's `template` (`None` when the model server reported none), or
/// `None` when it gets none (S-5.13, S-6.15).
pub(crate) fn kwargs(request: &Map<String, Value>, template: Option<&Template>) -> Option<Value> {
    let sent = request
        .get("chat_template_kwargs")
        .filter(|value| !value.is_null());
    let mut kwargs = match sent {
        Some(Value::Object(kwargs)) => kwargs.clone(),
        // Not an object: there is nothing to change in it.
        Some(other) => return Some(other.clone()),
        None => Map::new(),
    };
    for key in OWN_KEYS {
        kwargs.shift_remove(key);
    }
    let asked = Asked::read(request);
    match template.map(|template| template.kind) {
        None => {
            if let Some(on) = asked.said {
                kwargs.insert("enable_thinking".to_owned(), Value::Bool(on));
            }
        }
        Some(Kind::OnOffOnly) => {
            if let Some(on) = asked.on() {
                kwargs.insert("enable_thinking".to_owned(), Value::Bool(on));
            }
        }
        Some(Kind::OnOffAndEffort) => {
            let levels = template.map_or(&[][..], |template| &template.levels[..]);
            on_off_and_effort(&asked, levels, &mut kwargs);
        }
        Some(Kind::EffortOnly) => {
            let levels = template.map_or(&[][..], |template| &template.levels[..]);
            if let Some(effort) = effort_only(&asked, levels) {
                kwargs.insert("reasoning_effort".to_owned(), Value::String(effort));
            }
        }
        Some(Kind::AlwaysThinks | Kind::CannotThink) => {}
    }
    if template.is_some_and(|template| template.keeps_thinking)
        && let Some(preserve) = asked.preserve
    {
        kwargs.insert("preserve_thinking".to_owned(), Value::Bool(preserve));
    }
    (sent.is_some() || !kwargs.is_empty()).then_some(Value::Object(kwargs))
}

/// S-6.15 for an "on/off and effort" template offering `levels`.
fn on_off_and_effort(asked: &Asked, levels: &[String], kwargs: &mut Map<String, Value>) {
    let none = asked.effort.as_deref() == Some("none");
    let off = asked.said == Some(false) || none;
    let used = asked
        .effort
        .as_deref()
        .filter(|_| !off)
        .map(|effort| fit(effort, levels));
    if asked.said.is_some() || none || used.is_some() {
        kwargs.insert("enable_thinking".to_owned(), Value::Bool(!off));
    }
    if let Some(level) = used {
        kwargs.insert("reasoning_effort".to_owned(), Value::String(level));
    }
}

/// Where `level` stands among [`LEVELS`], weakest first.
fn rank(level: &str) -> Option<usize> {
    LEVELS.iter().position(|known| *known == level)
}

/// `effort` fitted to the template's `levels` (S-6.15): kept if offered;
/// `xhigh` becomes `max` when `max` is offered; else the strongest offered
/// level below it; else the weakest offered level, written to the log once.
pub(crate) fn fit(effort: &str, levels: &[String]) -> String {
    if levels.iter().any(|level| level == effort) {
        return effort.to_owned();
    }
    if effort == "xhigh" && levels.iter().any(|level| level == "max") {
        return "max".to_owned();
    }
    let asked = rank(effort);
    let ranked = levels
        .iter()
        .filter_map(|level| rank(level).map(|rank| (rank, level)));
    let below = ranked
        .clone()
        .filter(|(rank, _)| asked.is_some_and(|asked| *rank < asked))
        .max_by_key(|(rank, _)| *rank);
    if let Some((_, level)) = below {
        return level.clone();
    }
    let weakest = ranked
        .min_by_key(|(rank, _)| *rank)
        .map_or_else(|| effort.to_owned(), |(_, level)| level.clone());
    log_once(effort, &weakest, levels);
    weakest
}

/// Logs, once per run for each effort and set of levels, that `effort`
/// became the weakest offered level `weakest`.
fn log_once(effort: &str, weakest: &str, levels: &[String]) {
    static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let key = format!("{effort} {}", levels.join(","));
    let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
    if !logged.contains(&key) {
        tracing::info!(
            "reasoning_effort \"{effort}\" is not offered by the model's chat template ({}); using \"{weakest}\"",
            levels.join(", ")
        );
        logged.push(key);
    }
}

/// S-6.15's `reasoning_effort` for an "effort only" template allowing
/// `levels`, if any.
fn effort_only(asked: &Asked, levels: &[String]) -> Option<String> {
    if let Some(effort) = asked.effort.as_deref() {
        if levels.iter().any(|level| level == effort) {
            return Some(effort.to_owned());
        }
        if effort == "minimal" {
            return Some("low".to_owned());
        }
        if ["none", "low", "medium", "high"].contains(&effort) {
            return Some(effort.to_owned());
        }
    }
    match asked.on()? {
        true => Some("high".to_owned()),
        false if levels.iter().any(|level| level == "none") => Some("none".to_owned()),
        false => Some("low".to_owned()),
    }
}

#[cfg(test)]
#[path = "thinking-tests.rs"]
mod tests;
