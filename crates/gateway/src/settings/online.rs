//! Connections (`[[endpoint]]`, S-16.1) and online models (`[[model]]`,
//! S-16.2) as the Gateway uses them, read once [`super::schema`] and
//! [`super::rules`] have checked them, with the checks of S-16.2 and
//! S-16.24 that look inside one entry.
//!
//! A hand-written `[[model]]` with no `thinking` is listed as `never`, and
//! one with no `context` is listed without it (decision 437, provisional).

use crate::settings::problem::Kept;
use crate::settings::problem::Problems;
use crate::settings::store::Saved;
use reqwest::Url;
use serde_json::Map;
use serde_json::Value as Json;
use std::fmt;
use std::net::IpAddr;
use toml::Table;
use toml::Value;
/// The capability fields of an online model, in the list's order (S-9.3).
pub(crate) const CAPABILITIES: [&str; 9] = [
    "max_output",
    "default_temperature",
    "images",
    "parallel_tool_calls",
    "effort_levels",
    "default_effort",
    "adaptive_thinking",
    "voices",
    "provider",
];

/// An endpoint's `protocol` (S-16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    /// OpenAI's chat completions shape, and every server that copies it.
    OpenAi,
    /// Anthropic's own format (29a-2).
    Anthropic,
    /// Google's Gemini format (29a-3).
    Gemini,
}

/// One connection in effect. Its key is never shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
    /// `id`.
    pub(crate) id: String,
    /// `protocol`.
    pub(crate) protocol: Protocol,
    /// `base_url` without a trailing `/`.
    pub(crate) base_url: String,
    /// The key in effect (S-2.2): the file's, else the saved one; `None`
    /// when there is none or the saved one must be entered again (S-16.13).
    pub(crate) api_key: Option<String>,
    /// `headers`, in the file's order.
    pub(crate) headers: Vec<(String, String)>,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("id", &self.id)
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("headers", &self.headers.len())
            .finish()
    }
}

/// One online model in effect.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OnlineModel {
    /// `name`, the public name requests use.
    pub(crate) name: String,
    /// `kind`; `chat` when left out.
    pub(crate) kind: String,
    /// `description`; `""` when left out.
    pub(crate) description: String,
    /// `context`, when written.
    pub(crate) context: Option<u64>,
    /// `thinking`; `never` when left out.
    pub(crate) thinking: String,
    /// `upstream`; `name` when left out.
    pub(crate) upstream: String,
    /// The first of `endpoints`, which serves every request (S-16.2).
    pub(crate) endpoint: String,
    /// The capability fields set, in [`CAPABILITIES`]' order, from the entry
    /// or its `[model.capabilities]` table.
    pub(crate) capabilities: Map<String, Json>,
}

/// The connections and online models in effect.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Online {
    /// The `[[endpoint]]` entries, in the file's order.
    pub(crate) endpoints: Vec<Endpoint>,
    /// The `[[model]]` entries that can answer now (S-16.3), in order:
    /// `speech` models are kept in the file but neither listed nor served.
    pub(crate) models: Vec<OnlineModel>,
}

impl Online {
    /// The entries `endpoints` and `models` give, each endpoint with the
    /// file's key ([`Self::fill_saved`] adds the saved ones).
    pub(crate) fn of(endpoints: &[Table], models: &[Table]) -> Self {
        let endpoints = endpoints
            .iter()
            .map(|entry| {
                let id = text(entry, "id").unwrap_or_default().to_owned();
                let api_key = text(entry, "api_key")
                    .filter(|key| !key.trim().is_empty())
                    .map(str::to_owned);
                let headers = entry
                    .get("headers")
                    .and_then(Value::as_table)
                    .into_iter()
                    .flatten()
                    .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                    .collect();
                Endpoint {
                    protocol: match text(entry, "protocol") {
                        Some("anthropic") => Protocol::Anthropic,
                        Some("gemini") => Protocol::Gemini,
                        _ => Protocol::OpenAi,
                    },
                    base_url: text(entry, "base_url")
                        .unwrap_or_default()
                        .trim()
                        .trim_end_matches('/')
                        .to_owned(),
                    id,
                    api_key,
                    headers,
                }
            })
            .collect();
        let models = models
            .iter()
            .filter(|entry| text(entry, "kind") != Some("speech"))
            .map(model)
            .collect();
        Self { endpoints, models }
    }

    /// Gives each endpoint with no key in the file its key saved from the
    /// Settings page, when it can be read (S-2.2, S-2.14).
    pub(crate) fn fill_saved(&mut self, saved: &Saved) {
        for endpoint in &mut self.endpoints {
            if endpoint.api_key.is_none() {
                endpoint.api_key = saved
                    .value(&format!("endpoint.{}.api_key", endpoint.id))
                    .filter(|key| !key.trim().is_empty())
                    .map(str::to_owned);
            }
        }
    }

    /// The online model named `name`, with the endpoint that serves it.
    pub(crate) fn find(&self, name: &str) -> Option<(&OnlineModel, &Endpoint)> {
        let model = self.models.iter().find(|model| model.name == name)?;
        let endpoint = self.endpoints.iter().find(|e| e.id == model.endpoint)?;
        Some((model, endpoint))
    }
}

/// One `[[model]]` entry as used.
fn model(entry: &Table) -> OnlineModel {
    let name = text(entry, "name").unwrap_or_default().to_owned();
    let table = entry.get("capabilities").and_then(Value::as_table);
    let mut capabilities = Map::new();
    for key in CAPABILITIES {
        let value = entry.get(key).or_else(|| table.and_then(|t| t.get(key)));
        if let Some(value) = value.and_then(|value| serde_json::to_value(value).ok()) {
            capabilities.insert(key.to_owned(), value);
        }
    }
    OnlineModel {
        kind: text(entry, "kind").unwrap_or("chat").to_owned(),
        description: text(entry, "description").unwrap_or_default().to_owned(),
        context: entry
            .get("context")
            .and_then(Value::as_integer)
            .and_then(|context| u64::try_from(context).ok()),
        thinking: text(entry, "thinking").unwrap_or("never").to_owned(),
        upstream: text(entry, "upstream").unwrap_or(&name).to_owned(),
        endpoint: entry
            .get("endpoints")
            .and_then(Value::as_array)
            .and_then(|list| list.first())
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        name,
        capabilities,
    }
}

/// Adds the problems of S-16.2's rules inside one `[[model]]` entry and of
/// S-16.24's address check of each `[[endpoint]]`. In a staged edit
/// (`on_disk`, the file on disk now), an address on this computer or the
/// home network is refused too, unless it is that connection's address
/// already in the file (decision 439).
pub(super) fn check(
    document: &Table,
    on_disk: Option<&Table>,
    kept: &Kept,
    problems: &mut Problems,
) {
    for (index, endpoint) in entries(document, "endpoint") {
        let id = text(endpoint, "id").unwrap_or_default();
        let Some(value) = text(endpoint, "base_url").map(str::trim) else {
            continue;
        };
        // A trailing `/` is the same address (S-16.1), as the routes
        // compare them (S-16.27).
        let bare = |address: &str| address.trim().trim_end_matches('/').to_owned();
        let in_file = on_disk.is_none_or(|disk| {
            entries(disk, "endpoint").any(|(_, entry)| {
                text(entry, "id") == Some(id)
                    && text(entry, "base_url").map(bare) == Some(bare(value))
            })
        });
        let checked = address(value).and_then(|()| {
            if !in_file && is_nearby(value) {
                Err("is on this computer or the home network: such an address can only be written in gateway.toml by hand")
            } else {
                Ok(())
            }
        });
        if let Err(reason) = checked {
            problems.at(
                kept.item("endpoint", index).then("base_url"),
                format!("endpoint \"{id}\".base_url: {value} {reason}"),
            );
        }
    }
    for (index, entry) in entries(document, "model") {
        let at = kept.item("model", index);
        let name = text(entry, "name").unwrap_or_default();
        let field = |key: &str| {
            entry.get(key).or_else(|| {
                entry
                    .get("capabilities")
                    .and_then(Value::as_table)
                    .and_then(|table| table.get(key))
            })
        };
        let kind = text(entry, "kind").unwrap_or("chat");
        let thinking = text(entry, "thinking");
        let mut problem = |key: &str, message: String| problems.at(at.clone().then(key), message);
        if thinking.is_some() && kind != "chat" {
            problem(
                "thinking",
                format!("model \"{name}\".thinking: only chat models have it"),
            );
        }
        let levels: Vec<&str> = field("effort_levels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if let Some(effort) = field("default_effort").and_then(Value::as_str) {
            if field("effort_levels").is_none() {
                problem(
                    "default_effort",
                    format!("model \"{name}\".default_effort: needs effort_levels"),
                );
            } else if !levels.contains(&effort) {
                problem(
                    "default_effort",
                    format!("model \"{name}\".default_effort: must be one of effort_levels"),
                );
            }
        }
        let effort_set = ["effort_levels", "default_effort", "adaptive_thinking"]
            .into_iter()
            .find(|key| field(key).is_some());
        if let Some(key) = effort_set
            && thinking.unwrap_or("never") == "never"
        {
            problem(
                key,
                format!("model \"{name}\": effort fields need thinking other than never"),
            );
        }
        let whole = |key: &str| field(key).and_then(Value::as_integer);
        if let (Some(most), Some(context)) = (whole("max_output"), whole("context"))
            && most > context
        {
            problem(
                "max_output",
                format!("model \"{name}\".max_output: not above context"),
            );
        }
        // An empty list names no voices (decision 438).
        let voices = field("voices")
            .and_then(Value::as_array)
            .is_some_and(|voices| !voices.is_empty());
        if voices && kind != "speech" {
            problem(
                "voices",
                format!("model \"{name}\".voices: only speech models have it"),
            );
        }
    }
}

/// S-16.24's check of an address written in `gateway.toml`: the reason
/// it is refused, after the address, or nothing.
pub(crate) fn address(value: &str) -> Result<(), &'static str> {
    let lower = value.to_ascii_lowercase();
    let after_scheme = ["http://", "https://"]
        .into_iter()
        .find_map(|scheme| lower.strip_prefix(scheme));
    let Ok(url) = Url::parse(value) else {
        return Err(match after_scheme {
            Some(rest) if rest.is_empty() || rest.starts_with(['/', '?', '#']) => "has no host",
            _ => "is not a URL",
        });
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Err("must start with http:// or https://");
    }
    let Some(host) = url.host_str().filter(|host| !host.is_empty()) else {
        return Err("has no host");
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let metadata = match bare.parse::<IpAddr>() {
        Ok(ip) => is_metadata(ip),
        Err(_) => matches!(
            bare.trim_end_matches('.').to_ascii_lowercase().as_str(),
            "metadata.google.internal" | "metadata.goog" | "metadata"
        ),
    };
    if metadata {
        return Err("points at a cloud metadata address, which is not allowed");
    }
    Ok(())
}

/// Whether the address `value` (already a URL) names this computer or the
/// home network (S-16.24): `localhost`, a `.localhost` or `.local` name,
/// or a loopback, private, shared, unspecified, link-local, site-local or
/// unique-local address, an IPv4 one written as IPv6 included. Names that
/// only look up to such addresses pass until S-16.42 (KNOWN-PROBLEMS.md).
pub(crate) fn is_nearby(value: &str) -> bool {
    let Some(host) = Url::parse(value)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
    else {
        return false;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_unspecified()
                || ip.is_link_local()
                || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64)
        }
        Ok(IpAddr::V6(ip)) => {
            // An IPv4-compatible address (`::a.b.c.d`) counts as its IPv4
            // address.
            let segments = ip.segments();
            let compatible = segments[..6].iter().all(|part| *part == 0)
                && segments[6] != 0
                && is_nearby(&format!(
                    "http://{}/",
                    std::net::Ipv4Addr::from(
                        u32::try_from(ip.to_bits() & 0xffff_ffff).unwrap_or_default()
                    )
                ));
            ip.is_loopback()
                || ip.is_unspecified()
                || compatible
                || (segments[0] & 0xfe00) == 0xfc00
                || (segments[0] & 0xffc0) == 0xfe80
                || (segments[0] & 0xffc0) == 0xfec0
        }
        Err(_) => {
            let name = bare.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost"
                || [".localhost", ".local"].iter().any(|suffix| {
                    name.strip_suffix(suffix)
                        .is_some_and(|rest| !rest.is_empty())
                })
        }
    }
}

/// Whether `ip` is a cloud metadata address (S-16.24).
fn is_metadata(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_link_local() || ip.octets() == [100, 100, 100, 200],
        IpAddr::V6(ip) => {
            (ip.segments()[0] & 0xffc0) == 0xfe80
                || ip == std::net::Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
        }
    }
}

/// The entries of the list `name`, each with its place in the list.
fn entries<'a>(document: &'a Table, name: &str) -> impl Iterator<Item = (usize, &'a Table)> {
    document
        .get(name)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, entry)| Some((index, entry.as_table()?)))
}

/// The text of `key` in `table`, if it is text.
fn text<'a>(table: &'a Table, key: &str) -> Option<&'a str> {
    table.get(key).and_then(Value::as_str)
}

#[cfg(test)]
#[path = "online-tests.rs"]
mod tests;
