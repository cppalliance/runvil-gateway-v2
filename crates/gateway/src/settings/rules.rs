//! The checks that look at several keys or entries at once (S-2.4, S-2.5):
//! names used twice, profiles, connections and the models naming them,
//! aliases, speech models in profiles, and a few rules inside one entry
//! (with the `sha256` pins', `super::pins`).
//! They run on the document once [`super::schema`] has removed the values
//! of the wrong kind.

use crate::settings::problem::Kept;
use crate::settings::problem::Place;
use crate::settings::problem::Problems;
use std::collections::BTreeSet;
use toml::Table;
use toml::Value;
/// Adds a problem to `problems` for each rule `document` breaks, each
/// entry named at its place as sent (`kept`).
pub(super) fn check(document: &Table, kept: &Kept, problems: &mut Problems) {
    model_names(document, kept, problems);
    profiles(document, kept, problems);
    endpoints(document, kept, problems);
    aliases(document, kept, problems);
    local_models(document, kept, problems);
    crate::settings::model::check_pins(document, kept, problems);
    web_search(document, problems);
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

/// The texts of the list `key` in `table`.
fn texts<'a>(table: &'a Table, key: &str) -> Vec<&'a str> {
    table
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// The `name` of every entry of the list `section`.
fn names<'a>(document: &'a Table, section: &str) -> Vec<&'a str> {
    entries(document, section)
        .filter_map(|(_, entry)| text(entry, "name"))
        .collect()
}

/// S-2.4: a model name used more than once among `[[model]]`,
/// `[[local_model]]` and `[[stt_model]]`.
/// The problem points at the first repeat.
fn model_names(document: &Table, kept: &Kept, problems: &mut Problems) {
    let mut seen = BTreeSet::new();
    let mut reported = BTreeSet::new();
    for section in ["model", "local_model", "stt_model"] {
        for (index, entry) in entries(document, section) {
            let Some(name) = text(entry, "name") else {
                continue;
            };
            if !seen.insert(name) && reported.insert(name) {
                problems.at(
                    kept.item(section, index).then("name"),
                    format!("model name \"{name}\" is used more than once"),
                );
            }
        }
    }
}

/// S-2.5 and S-23.3: the profiles' names and the models they name.
fn profiles(document: &Table, kept: &Kept, problems: &mut Problems) {
    let local = names(document, "local_model");
    let online = names(document, "model");
    let speech: Vec<(&str, &str)> = entries(document, "stt_model")
        .filter_map(|(_, entry)| Some((text(entry, "name")?, text(entry, "role")?)))
        .collect();
    let mut seen = BTreeSet::new();
    for (index, profile) in entries(document, "profile") {
        let Some(name) = text(profile, "name") else {
            continue;
        };
        let at = kept.item("profile", index);
        if let Some(problem) = profile_name_problem(name) {
            problems.at(at.clone().then("name"), problem);
        }
        if !seen.insert(name) {
            problems.at(
                at.clone().then("name"),
                format!("profile name \"{name}\" is used more than once"),
            );
        }
        let mut named = BTreeSet::new();
        let (mut interim, mut last) = (Vec::new(), Vec::new());
        for (index, model) in texts(profile, "models").into_iter().enumerate() {
            let here = at.clone().then("models").at(index);
            if !named.insert(model) {
                problems.at(
                    here,
                    format!("profile \"{name}\" names \"{model}\" more than once"),
                );
            } else if let Some((_, role)) = speech.iter().find(|(speech, _)| *speech == model) {
                if *role == "interim" {
                    interim.push(model);
                } else {
                    last.push(model);
                }
            } else if online.contains(&model) {
                problems.at(here, format!(
                    "profile \"{name}\" names the online model \"{model}\"; profiles name only [[local_model]] and [[stt_model]] entries"
                ));
            } else if !local.contains(&model) {
                problems.at(here, format!(
                    "profile \"{name}\" names \"{model}\", which is not a [[local_model]] or [[stt_model]] entry"
                ));
            }
        }
        for (role, models) in [("interim", &interim), ("final", &last)] {
            if let [first, second, ..] = models.as_slice() {
                problems.at(at.clone().then("models"), format!(
                    "profile \"{name}\" names more than one {role} speech model: {first} and {second}"
                ));
            }
        }
        if let (Some(model), true) = (last.first(), interim.is_empty()) {
            problems.at(at.clone().then("models"), format!(
                "profile \"{name}\" names the final speech model {model} without an interim one; add one interim speech model or remove the final one"
            ));
        }
    }
}

/// What is wrong with the profile name `name`, if anything (S-2.5).
fn profile_name_problem(name: &str) -> Option<String> {
    if name.is_empty() {
        Some("a [[profile]] has an empty name".to_owned())
    } else if name.trim() != name {
        Some(format!("profile \"{name}\": the name has spaces around it"))
    } else if name == "." || name == ".." {
        Some(format!("profile \"{name}\": the name cannot be . or .."))
    } else if name.contains(['/', '\\']) {
        Some(format!("profile \"{name}\": the name cannot hold / or \\"))
    } else {
        None
    }
}

/// S-16.1 and S-16.2: connection ids, and the connections each online
/// model names.
fn endpoints(document: &Table, kept: &Kept, problems: &mut Problems) {
    let mut ids = BTreeSet::new();
    for (index, endpoint) in entries(document, "endpoint") {
        let at = kept.item("endpoint", index).then("id");
        match text(endpoint, "id") {
            None | Some("") => problems.at(at, "an [[endpoint]] has an empty id"),
            Some(id) => {
                if !ids.insert(id) {
                    problems.at(at, format!("endpoint id \"{id}\" is used more than once"));
                }
            }
        }
    }
    for (index, model) in entries(document, "model") {
        let name = text(model, "name").unwrap_or_default();
        let named = texts(model, "endpoints");
        let at = kept.item("model", index).then("endpoints");
        if named.is_empty() {
            problems.at(at.clone(), format!("model \"{name}\" has no endpoints"));
        }
        for (index, id) in named.into_iter().enumerate() {
            if !ids.contains(id) {
                problems.at(
                    at.clone().at(index),
                    format!("model \"{name}\" names endpoint \"{id}\", which is not defined"),
                );
            }
        }
    }
}

/// S-9.12: the aliases.
fn aliases(document: &Table, kept: &Kept, problems: &mut Problems) {
    let aliases: Vec<(Place, String, String)> = entries(document, "alias")
        .filter_map(|(index, alias)| {
            Some((
                kept.item("alias", index),
                text(alias, "name")?.trim().to_owned(),
                text(alias, "model")?.trim().to_owned(),
            ))
        })
        .collect();
    if aliases.len() > 100 {
        problems.at(
            Place::key(&["alias"]),
            "At most 100 model aliases are allowed.",
        );
    }
    // Letter case is ignored for plain letters only, as the alias routes
    // match names (E-1.11): the Kelvin sign is not "k".
    let models: Vec<String> = names(document, "local_model")
        .into_iter()
        .chain(names(document, "model"))
        .map(str::to_ascii_lowercase)
        .collect();
    let alias_names: Vec<String> = aliases
        .iter()
        .map(|(_, name, _)| name.to_ascii_lowercase())
        .collect();
    let mut seen = BTreeSet::new();
    for (place, name, model) in &aliases {
        let lower = name.to_ascii_lowercase();
        let at = |key: &str| place.clone().then(key);
        if lower == "default" {
            problems.at(
                at("name"),
                "'default' is reserved and cannot be an alias name.",
            );
        } else if !alias_name_ok(name) {
            problems.at(at("name"), format!(
                "Alias name '{name}' must be 1 to 64 letters, digits, '.', '_' or '-' and start with a letter or digit."
            ));
        }
        if model.is_empty() || model.chars().count() > 512 {
            problems.at(
                at("model"),
                format!("Alias '{name}' needs a model to point at."),
            );
        }
        if !seen.insert(lower.clone()) {
            problems.at(at("name"), format!("Alias '{name}' is defined twice."));
        }
        if alias_names.contains(&model.to_ascii_lowercase()) {
            problems.at(
                at("model"),
                format!("Alias '{name}' cannot point at another alias."),
            );
        }
        if models.contains(&lower) {
            problems.at(
                at("name"),
                format!("'{name}' is already the name of a model on this server."),
            );
        }
    }
}

/// Whether `name` is 1 to 64 ASCII letters, digits, `.`, `_` and `-`,
/// starting with a letter or digit (S-9.12).
fn alias_name_ok(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
}

/// Rules inside one `[[local_model]]` entry: `max_output` not above
/// `context` (S-9.2), the projector `"auto"` (S-14.34), and helper-model
/// decoding only for chat models (S-15.30).
fn local_models(document: &Table, kept: &Kept, problems: &mut Problems) {
    for (index, model) in entries(document, "local_model") {
        let name = text(model, "name").unwrap_or_default();
        let at = kept.item("local_model", index);
        let whole = |key| model.get(key).and_then(Value::as_integer);
        if let (Some(max_output), Some(context)) = (whole("max_output"), whole("context"))
            && max_output > context
        {
            problems.at(at.clone().then("max_output"), format!(
                "local_model \"{name}\".max_output: a whole number from 1 up, and not above context"
            ));
        }
        let projector = model
            .get("multimodal_projector")
            .and_then(Value::as_table)
            .and_then(|projector| text(projector, "source"));
        if projector == Some("auto") && !is_repo_source(text(model, "source").unwrap_or_default()) {
            let place = at.clone().then("multimodal_projector").then("source");
            problems.at(place, format!(
                "local_model \"{name}\": multimodal_projector source \"auto\" needs a model source of the form org/repo:QUANT; give the projector's file instead"
            ));
        }
        if model.contains_key("speculative")
            && matches!(text(model, "kind"), Some("embedding" | "classifier"))
        {
            problems.at(
                at.clone().then("speculative"),
                format!("local_model \"{name}\": speculative decoding is only for chat models"),
            );
        }
    }
}

/// Whether `source` is written `org/repo:QUANT` (S-18.2).
fn is_repo_source(source: &str) -> bool {
    source.split_once(':').is_some_and(|(repo, quant)| {
        !quant.is_empty()
            && !quant.contains(['/', '\\'])
            && repo.split_once('/').is_some_and(|(org, name)| {
                !org.is_empty() && !name.is_empty() && !name.contains('/')
            })
    })
}

/// S-23.8: `[tools.web_search]` needs its provider, and its default count
/// may not exceed its most.
fn web_search(document: &Table, problems: &mut Problems) {
    let Some(search) = document
        .get("tools")
        .and_then(Value::as_table)
        .and_then(|tools| tools.get("web_search"))
        .and_then(Value::as_table)
    else {
        return;
    };
    if !search.contains_key("provider") {
        problems.at(
            Place::setting("tools.web_search.provider"),
            "tools.web_search.provider must be brave",
        );
    }
    let whole = |key, default| {
        search
            .get(key)
            .and_then(Value::as_integer)
            .unwrap_or(default)
    };
    if whole("default_count", 10) > whole("max_count", 20) {
        problems.at(
            Place::setting("tools.web_search.default_count"),
            "tools.web_search.default_count must not exceed max_count",
        );
    }
}
