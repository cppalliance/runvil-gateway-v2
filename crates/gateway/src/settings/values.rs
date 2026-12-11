//! The checks of values whose rule is more than a kind and a range, each
//! giving the spec's message (with `{at}` and `{key}` to fill in) when the
//! value breaks it.

use crate::settings::schema::Check;
use crate::settings::schema::number;
use axum::http::HeaderName;
use axum::http::HeaderValue;
use reqwest::Url;
use std::net::IpAddr;
use toml::Value;
/// `[server] cors_origins` (S-3.19): a list of website origins.
pub(super) fn origins(value: &Value) -> Option<String> {
    let Value::Array(items) = value else {
        return Some("server.cors_origins: a list of website origins".to_owned());
    };
    items.iter().find_map(|item| match item.as_str() {
        None => Some("server.cors_origins: a list of website origins".to_owned()),
        Some(text) if is_origin(text) => None,
        Some(text) => Some(format!(
            "server.cors_origins: \"{text}\" is not a website origin (scheme://host[:port], no path; \"*\" is not allowed)"
        )),
    })
}

/// A list of website origins: [`origins`], with its shape (E-2.3).
pub(super) const ORIGINS: Check =
    Check::new(origins, r#"{"type": "array", "items": {"type": "string"}}"#);

/// Whether `text` is `http://` or `https://`, a host name or address, an
/// optional port, and nothing after it.
fn is_origin(text: &str) -> bool {
    let Some(rest) = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"))
    else {
        return false;
    };
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !rest.ends_with(']') => (host, Some(port)),
        _ => (rest, None),
    };
    let bracketed = host.starts_with('[') && host.ends_with(']');
    let host_ok = !host.is_empty()
        && (bracketed || !host.contains(['[', ']', ':']))
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-.[]:".contains(c));
    let port_ok = port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0));
    host_ok && port_ok
}

/// `[server] cloud_models_url` (ENHANCEMENTS.md E-1.24): an `https://`
/// address.
pub(super) fn https_address(value: &Value) -> Option<String> {
    let ok = value
        .as_str()
        .and_then(|text| text.strip_prefix("https://"))
        .is_some_and(|rest| !rest.is_empty());
    (!ok).then(|| "server.cloud_models_url must be an https:// address".to_owned())
}

/// An `https://` address: [`https_address`], with its shape (E-2.3).
pub(super) const HTTPS_ADDRESS: Check = Check::new(
    https_address,
    r#"{"type": "string", "pattern": "^https://."}"#,
);

/// `[tools.web_search] base_url` (S-23.8): an `http://` or `https://`
/// address, and a plain `http://` one only on this computer (decision 512
/// item 9), so the provider's key never travels unencrypted.
pub(super) fn web_address(value: &Value) -> Option<String> {
    let text = value.as_str().unwrap_or_default();
    let plain = text.strip_prefix("http://");
    let ok = plain
        .or_else(|| text.strip_prefix("https://"))
        .is_some_and(|rest| !rest.is_empty());
    if !ok {
        return Some("tools.web_search.base_url must be an http:// or https:// address".to_owned());
    }
    (plain.is_some() && !on_this_computer(text)).then(|| {
        "tools.web_search.base_url must be an https:// address unless it is on this computer \
         (localhost, 127.x.x.x or ::1), so the key is never sent unencrypted"
            .to_owned()
    })
}

/// An `http://` or `https://` address: [`web_address`], with its shape (E-2.3).
pub(super) const WEB_ADDRESS: Check = Check::new(
    web_address,
    r#"{"type": "string", "pattern": "^https?://."}"#,
);

/// Whether the address `text` names this computer: `localhost` (one
/// closing `.` allowed), an address in 127.0.0.0/8, or `::1` (an IPv4 one
/// written as IPv6 too). Other names, even ones ending `.localhost`, are
/// not.
fn on_this_computer(text: &str) -> bool {
    let Some(host) = Url::parse(text)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
    else {
        return false;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(ip) => ip.to_canonical().is_loopback(),
        Err(_) => matches!(bare, "localhost" | "localhost."),
    }
}

/// `[tools.web_search]` counts (S-23.8): a whole number from 1 to 255.
pub(super) fn count(value: &Value) -> Option<String> {
    match value.as_integer() {
        Some(1..=255) => None,
        Some(..=0) => Some("{at}.{key} must be at least 1".to_owned()),
        _ => Some("{at}.{key}: a whole number from 1 to 255".to_owned()),
    }
}

/// A count from 1 to 255: [`count`], with its shape (E-2.3).
pub(super) const COUNT: Check = Check::new(
    count,
    r#"{"type": "integer", "minimum": 1, "maximum": 255}"#,
);

/// `[tools.web_search] default_freshness` (S-23.8).
pub(super) fn freshness(value: &Value) -> Option<String> {
    let text = value.as_str().unwrap_or("?");
    (!(text.is_empty() || crate::settings::is_freshness(text))).then(|| {
        format!("tools.web_search.default_freshness \"{text}\" is not one of pd, pw, pm, py or a date range")
    })
}

/// A freshness, or empty: [`freshness`], with its shape (E-2.3).
pub(super) const FRESHNESS: Check = Check::new(
    freshness,
    r#"{"type": "string", "pattern": "^(|pd|pw|pm|py|[0-9]{4}-[0-9]{2}-[0-9]{2}to[0-9]{4}-[0-9]{2}-[0-9]{2})$"}"#,
);

/// `[tools.web_search] default_safesearch` (S-23.8).
pub(super) fn safesearch(value: &Value) -> Option<String> {
    let text = value.as_str().unwrap_or("?");
    (!matches!(text, "" | "off" | "moderate" | "strict")).then(|| {
        format!(
            "tools.web_search.default_safesearch \"{text}\" is not off, moderate, strict or empty"
        )
    })
}

/// A safe search value, or empty: [`safesearch`], with its shape (E-2.3).
pub(super) const SAFESEARCH: Check = Check::new(
    safesearch,
    r#"{"type": "string", "enum": ["", "off", "moderate", "strict"]}"#,
);

/// `[downloads] speed_limit_mbps` (S-2.24): 0, or a number above zero.
pub(super) fn speed_limit(value: &Value) -> Option<String> {
    (!number(value).is_some_and(|number| number >= 0.0)).then(|| {
        "downloads.speed_limit_mbps must be a number of Mbit/s above zero, or 0 for no limit"
            .to_owned()
    })
}

/// A speed limit, 0 for none: [`speed_limit`], with its shape (E-2.3).
pub(super) const SPEED_LIMIT: Check =
    Check::new(speed_limit, r#"{"type": "number", "minimum": 0}"#);

/// `[local] idle_unload_seconds` (S-10.15): 0, or at least 60.
pub(super) fn idle_unload(value: &Value) -> Option<String> {
    (!matches!(value.as_integer(), Some(0 | 60..)))
        .then(|| "local.idle_unload_seconds must be 0 (off) or at least 60".to_owned())
}

/// 0, or at least 60: [`idle_unload`], with its shape (E-2.3).
pub(super) const IDLE_UNLOAD: Check = Check::new(
    idle_unload,
    r#"{"anyOf": [{"type": "integer", "const": 0}, {"type": "integer", "minimum": 60}]}"#,
);

/// `[local] scan_dirs` (S-2.23): folders, or `{ path, subfolders }` tables.
pub(super) fn scan_dirs(value: &Value) -> Option<String> {
    let item_ok = |item: &Value| match item {
        Value::String(_) => true,
        Value::Table(table) => {
            table.get("path").is_some_and(Value::is_str)
                && table.get("subfolders").is_none_or(Value::is_bool)
                && table.keys().all(|key| key == "path" || key == "subfolders")
        }
        _ => false,
    };
    let ok = value
        .as_array()
        .is_some_and(|items| items.iter().all(item_ok));
    (!ok).then(|| {
        "local.scan_dirs: a list of folders, or tables { path = \"<folder>\", subfolders = true }"
            .to_owned()
    })
}

/// Folders, or `{ path, subfolders }` tables: [`scan_dirs`], with its shape (E-2.3).
pub(super) const SCAN_DIRS: Check = Check::new(
    scan_dirs,
    r#"{"type": "array", "items": {"anyOf": [{"type": "string"}, {"type": "object", "properties": {"path": {"type": "string"}, "subfolders": {"type": "boolean"}}, "required": ["path"], "additionalProperties": false}]}}"#,
);

/// `gpu_layers` (S-11.2): `"auto"`, or a whole number from -1 up; `true` or
/// `false` is a boolean where a number belongs (S-11.2, S-11.7).
pub(super) fn gpu_layers(value: &Value) -> Option<String> {
    if value.is_bool() {
        return Some("{at}: `gpu_layers`: Expected a number, got a boolean.".to_owned());
    }
    let ok = match value {
        Value::String(text) => text == "auto",
        Value::Integer(number) => (-1..=2_147_483_647).contains(number),
        _ => false,
    };
    (!ok).then(|| {
        "{at}: `gpu_layers` must be \"auto\" or a whole number from -1 to 2147483647".to_owned()
    })
}

/// `memory_mapping` (S-11.2): one of its values, spaces and letter case
/// aside.
pub(super) fn memory_mapping(value: &Value) -> Option<String> {
    const VALUES: [&str; 6] = ["auto", "none", "mmap", "mlock", "mmap-mlock", "direct-io"];
    let ok = value
        .as_str()
        .is_some_and(|text| VALUES.contains(&text.trim().to_ascii_lowercase().as_str()));
    (!ok).then(|| {
        "{at}: `memory_mapping` must be one of auto, none, mmap, mlock, mmap-mlock, direct-io"
            .to_owned()
    })
}

/// `reasoning_budget` (S-6.18): a whole number from -1 to 2147483647.
pub(super) fn reasoning_budget(value: &Value) -> Option<String> {
    budget_problem(value.as_integer()).map(|problem| format!("{{at}}: {problem}"))
}

/// S-6.18's problem with the thinking budget `budget` (`None` when it is
/// not a whole number), if any; also for `--reasoning-budget` in a checked
/// `extra_args` list (S-11.15, step 5).
pub(crate) fn budget_problem(budget: Option<i64>) -> Option<String> {
    let start = "llama-server --reasoning-budget requires";
    match budget {
        None => Some(format!("{start} an integer value")),
        Some(..-1) => Some(format!("{start} a value of at least -1")),
        Some(2_147_483_648..) => Some(format!("{start} a value of at most 2147483647")),
        Some(_) => None,
    }
}

/// The largest `chat_template`, in bytes of UTF-8 (S-11.18).
pub(crate) const TEMPLATE_LIMIT: usize = 524_288;

/// `chat_template` (S-11.18): text of at most [`TEMPLATE_LIMIT`] bytes. Its
/// contents are checked only when S-11.21 says ([`super::model_edits`]).
pub(super) fn chat_template(value: &Value) -> Option<String> {
    match value.as_str() {
        None => Some("{at}: `chat_template` must be a string".to_owned()),
        Some(text) if text.len() > TEMPLATE_LIMIT => {
            Some("{at}: Chat template exceeds the 524288-byte limit.".to_owned())
        }
        Some(_) => None,
    }
}

/// `reasoning_budget_message` (S-6.19).
pub(super) fn reasoning_budget_message(value: &Value) -> Option<String> {
    let Some(text) = value.as_str() else {
        return Some("{at}.reasoning_budget_message must be a string".to_owned());
    };
    if text.contains('\0') {
        Some(
            "{at}: llama-server --reasoning-budget-message cannot contain NUL characters."
                .to_owned(),
        )
    } else if text.len() > 8192 {
        Some(
            "{at}: llama-server --reasoning-budget-message exceeds the 8192-byte UTF-8 limit."
                .to_owned(),
        )
    } else {
        None
    }
}

/// `gpus` (S-12): a list of whole numbers.
pub(super) fn gpus(value: &Value) -> Option<String> {
    let ok = value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_integer));
    (!ok).then(|| "{at}: `gpus` must be a list of whole numbers".to_owned())
}

/// `tensor_split` (S-12): a list of numbers.
pub(super) fn tensor_split(value: &Value) -> Option<String> {
    let ok = value
        .as_array()
        .is_some_and(|items| items.iter().all(|item| number(item).is_some()));
    (!ok).then(|| "{at}: `tensor_split` must be a list of numbers".to_owned())
}

/// `adapters` (S-15.1): at most 8 `{ path, scale }` tables, each path once.
pub(super) fn adapters(value: &Value) -> Option<String> {
    let shape = "{at}: `adapters` must be a list of {\"path\": \"<adapter file>\", \"scale\": <0 to 2>} objects";
    let Some(items) = value.as_array() else {
        return Some(shape.to_owned());
    };
    let mut problems = Vec::new();
    let mut paths: Vec<&str> = Vec::new();
    for item in items {
        let Some(table) = item.as_table() else {
            return Some(shape.to_owned());
        };
        if let Some(key) = table.keys().find(|key| *key != "path" && *key != "scale") {
            problems.push(format!(
                "`adapters`: `{key}` is not an adapter field (use `path` and `scale`)"
            ));
        }
        let path = table.get("path").and_then(Value::as_str).map(str::trim);
        match path {
            Some(path) if !path.is_empty() && path.chars().count() <= 512 => {
                if paths.contains(&path) {
                    problems.push(format!(
                        "duplicate LoRA path '{path}'; list each adapter at most once"
                    ));
                }
                paths.push(path);
            }
            _ => problems.push("each LoRA needs a `path` of 1 to 512 characters".to_owned()),
        }
        if let Some(scale) = table.get("scale")
            && !number(scale).is_some_and(|scale| (0.0..=2.0).contains(&scale))
        {
            problems.push(format!(
                "LoRA '{}': `scale` must be a number from 0 to 2",
                path.unwrap_or_default()
            ));
        }
    }
    if items.len() > 8 {
        problems.push("`adapters` may name at most 8 adapters".to_owned());
    }
    (!problems.is_empty()).then(|| format!("{{at}}: {}", problems.join("; ")))
}

/// An endpoint's `headers` (S-16.1): a table of header names to text.
pub(super) fn headers(value: &Value) -> Option<String> {
    let Some(table) = value.as_table() else {
        return Some("{at}.headers: a table of text values".to_owned());
    };
    table.iter().find_map(|(name, value)| {
        if HeaderName::from_bytes(name.as_bytes()).is_err() {
            Some(format!("{{at}}: bad header name \"{name}\""))
        } else if value
            .as_str()
            .is_none_or(|text| HeaderValue::from_str(text).is_err())
        {
            Some(format!("{{at}}: bad value for header \"{name}\""))
        } else {
            None
        }
    })
}

/// An online model's `provider` (S-16.2).
pub(super) fn provider(value: &Value) -> Option<String> {
    let ok = value.as_str().is_some_and(|text| {
        text.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
    });
    (!ok).then(|| {
        "{at}.provider: lower-case letters, digits, \".\", \"_\" and \"-\" only".to_owned()
    })
}

/// A speech model's `source` (S-23.3): text, never a plain `http://` link.
pub(super) fn speech_source(value: &Value) -> Option<String> {
    match value.as_str() {
        None => Some("{at}.source: text".to_owned()),
        Some(link)
            if link
                .get(..7)
                .is_some_and(|start| start.eq_ignore_ascii_case("http://")) =>
        {
            Some(format!(
                "{{at}}: {link} is plain http; only https links may be downloaded"
            ))
        }
        Some(_) => None,
    }
}

/// A speech model's `sha256` (S-23.3): 64 hexadecimal digits, any letter
/// case, surrounding spaces ignored (as S-18.37, D-144).
pub(super) fn sha256(value: &Value) -> Option<String> {
    let ok = value
        .as_str()
        .map(str::trim)
        .is_some_and(|text| text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit()));
    (!ok).then(|| "{at}.sha256 must be 64 hexadecimal digits".to_owned())
}

/// `"auto"` or a layer count: [`gpu_layers`], with its shape (E-2.3).
pub(super) const GPU_LAYERS: Check = Check::new(
    gpu_layers,
    r#"{"anyOf": [{"type": "string", "const": "auto"}, {"type": "integer", "minimum": -1, "maximum": 2147483647}]}"#,
);

/// A memory mapping value: [`memory_mapping`], with its shape (E-2.3):
/// text, since the Gateway also takes the values in other letter case and
/// with spaces around them (S-11.2); its words name the values.
pub(super) const MEMORY_MAPPING: Check = Check::new(memory_mapping, r#"{"type": "string"}"#);

/// A thinking budget: [`reasoning_budget`], with its shape (E-2.3).
pub(super) const REASONING_BUDGET: Check = Check::new(
    reasoning_budget,
    r#"{"type": "integer", "minimum": -1, "maximum": 2147483647}"#,
);

/// A chat template: [`chat_template`], with its shape (E-2.3).
pub(super) const CHAT_TEMPLATE: Check = Check::new(chat_template, r#"{"type": "string"}"#);

/// The budget's message: [`reasoning_budget_message`], with its shape (E-2.3).
pub(super) const REASONING_BUDGET_MESSAGE: Check =
    Check::new(reasoning_budget_message, r#"{"type": "string"}"#);

/// Card numbers: [`gpus`], with its shape (E-2.3).
pub(super) const GPUS: Check =
    Check::new(gpus, r#"{"type": "array", "items": {"type": "integer"}}"#);

/// The cards' shares: [`tensor_split`], with its shape (E-2.3).
pub(super) const TENSOR_SPLIT: Check = Check::new(
    tensor_split,
    r#"{"type": "array", "items": {"type": "number"}}"#,
);

/// Adapters: [`adapters`], with its shape (E-2.3). A path's 512
/// characters are counted after its surrounding spaces are removed
/// (S-15.1), so the shape gives no longest length; the key's words do.
pub(super) const ADAPTERS: Check = Check::new(
    adapters,
    r#"{"type": "array", "maxItems": 8, "items": {"type": "object", "properties": {"path": {"type": "string", "minLength": 1}, "scale": {"type": "number", "minimum": 0, "maximum": 2}}, "required": ["path"], "additionalProperties": false}}"#,
);

/// Headers: [`headers`], with its shape (E-2.3).
pub(super) const HEADERS: Check = Check::new(
    headers,
    r#"{"type": "object", "additionalProperties": {"type": "string"}}"#,
);

/// A maker's name: [`provider`], with its shape (E-2.3).
pub(super) const PROVIDER: Check = Check::new(
    provider,
    r#"{"type": "string", "pattern": "^[a-z0-9._-]*$"}"#,
);

/// A speech model's source: [`speech_source`], with its shape (E-2.3).
pub(super) const SPEECH_SOURCE: Check = Check::new(
    speech_source,
    r#"{"type": "string", "not": {"pattern": "^[Hh][Tt][Tt][Pp]://"}}"#,
);

/// A SHA-256 pin: [`sha256`], with its shape (E-2.3).
pub(super) const SHA256: Check = Check::new(
    sha256,
    r#"{"type": "string", "pattern": "^\\s*[0-9A-Fa-f]{64}\\s*$"}"#,
);

/// `[local] embedding_model` (S-15.39 step 1): text of the right length
/// and shape.
pub(super) fn embedding_model(value: &Value) -> Option<String> {
    match value.as_str() {
        None => Some("{at}.{key}: text".to_owned()),
        Some(name) => crate::llama::loads::idle::name_problem(name).map(str::to_owned),
    }
}

/// A Hugging Face model name: [`embedding_model`], with its shape (E-2.3).
pub(super) const EMBEDDING_MODEL: Check =
    Check::new(embedding_model, r#"{"type": "string", "minLength": 1}"#);
