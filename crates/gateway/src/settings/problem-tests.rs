use super::Kept;
use super::Place;
use super::Problem;
use super::Problems;
use crate::settings::SettingsError;
use crate::settings::parse;
use std::path::Path;
#[test]
fn e1_5_a_pointer_follows_keys_and_places_as_sent() {
    let pointer = |place: Place| place.pointer(Some("/config"));
    assert_eq!(
        pointer(Place::key(&["local", "max_queue"])),
        "/config/local/max_queue"
    );
    assert_eq!(
        pointer(Place::key(&["local", "scan_dirs"]).at(1)),
        "/config/local/scan_dirs/1"
    );
    assert_eq!(
        pointer(Place::item("local_model", 0).then("source")),
        "/config/local_model/0/source"
    );
    // RFC 6901's escapes, in keys and nowhere else.
    assert_eq!(pointer(Place::key(&["a/b~c", "d"])), "/config/a~1b~0c/d");
    assert_eq!(
        pointer(Place::setting("tools.web_search.api_key")),
        "/config/tools/web_search/api_key"
    );
    // An entry's place among those kept maps back to its place as sent.
    let mut kept = Kept::default();
    kept.keep("local_model", 1);
    kept.keep("local_model", 3);
    assert_eq!(
        pointer(kept.item("local_model", 1).then("context")),
        "/config/local_model/3/context"
    );
    assert_eq!(pointer(kept.item("alias", 2)), "/config/alias/2");
    // The whole document, and any place of a request with no body: "".
    assert_eq!(pointer(Place::whole()), "");
    assert_eq!(Place::key(&["local"]).pointer(None), "");
}

#[test]
fn e1_5_a_problem_said_twice_is_kept_once_with_its_place() {
    let mut problems = Problems::default();
    problems.push("twice");
    problems.at(Place::key(&["local"]), "once");
    problems.add(Problem::at(Place::key(&["timeouts"]), "twice").hinted("Fix it."));
    problems.dedupe();
    assert_eq!(problems.messages(), ["twice", "once"]);
    let listed = problems.listed(Some("/config"));
    assert_eq!(listed[0].pointer, "/config/timeouts");
    assert_eq!(listed[0].hint.as_deref(), Some("Fix it."));
    assert_eq!(problems.joined(), "twice; once");
}

/// Each problem of the settings file `text` with its pointer, as a
/// refusal of a body holding it as `config` would list it.
fn listed(text: &str) -> Vec<(String, String)> {
    let Err(SettingsError::Invalid { problems, .. }) = parse(Path::new("t.toml"), text) else {
        panic!("no problems in {text}");
    };
    problems
        .listed(Some("/config"))
        .into_iter()
        .map(|item| (item.pointer, item.message))
        .collect()
}

/// The pointer `listed` gives the problem whose message starts with
/// `start`.
fn pointer_of(found: &[(String, String)], start: &str) -> String {
    found
        .iter()
        .find(|(_, message)| message.starts_with(start))
        .unwrap_or_else(|| panic!("no problem {start:?} in {found:?}"))
        .0
        .clone()
}

#[test]
fn e1_5_each_check_ties_its_problem_to_the_setting() {
    let bad_scan = if cfg!(windows) {
        r"\\server\share"
    } else {
        "~/.unsloth/models"
    };
    let toml_bad = bad_scan.replace('\\', "\\\\");
    let text = format!(
        "config-version = 0\n\
        [server]\napi_key = \"k\"\nbind = \"nowhere\"\nnot_a_key = 1\n\
        [timeouts]\nload_stall_seconds = 0\n\
        [local]\nmax_queue = 0\nscan_dirs = [\"C:/m\", \"{toml_bad}\"]\n\
        [ui]\nfavorite_models = [\"${{NOT_SET_E1_5}}\"]\n\
        [tools.web_search]\nprovider = \"brave\"\ndefault_count = 30\nmax_count = 25\n\
        [[local_model]]\nname = \"good\"\nsource = \"C:/m/a.gguf\"\n\
        [[local_model]]\nname = \"bad\"\nsource = \"http://h.example/m.gguf\"\ncontext = 0\n\
        max_output = 10\n\
        [[local_model]]\nsource = \"C:/m/b.gguf\"\n\
        [[alias]]\nname = \"default\"\nmodel = \"good\"\n\
        [[profile]]\nname = \"p\"\nmodels = [\"good\", \"missing\"]\n"
    );
    let found = listed(&text);
    for (start, pointer) in [
        ("server.bind", "/config/server/bind"),
        (
            "unknown setting server.not_a_key",
            "/config/server/not_a_key",
        ),
        (
            "timeouts.load_stall_seconds",
            "/config/timeouts/load_stall_seconds",
        ),
        ("local.max_queue", "/config/local/max_queue"),
        ("local.scan_dirs (", "/config/local/scan_dirs/1"),
        ("the variable NOT_SET_E1_5", "/config/ui/favorite_models/0"),
        (
            "tools.web_search.default_count",
            "/config/tools/web_search/default_count",
        ),
        (
            "local_model \"bad\": `context`",
            "/config/local_model/1/context",
        ),
        (
            "local_model \"bad\": http://",
            "/config/local_model/1/source",
        ),
        (
            "local_model #3: name is missing",
            "/config/local_model/2/name",
        ),
        ("'default' is reserved", "/config/alias/0/name"),
        (
            "profile \"p\" names \"missing\"",
            "/config/profile/0/models/1",
        ),
    ] {
        assert_eq!(pointer_of(&found, start), pointer, "{start}");
    }
    // The `.env`-free start-up check has nothing more to place: every
    // problem found here has a field.
    assert!(
        found.iter().all(|(pointer, _)| !pointer.is_empty()),
        "{found:?}"
    );
}

#[test]
fn e1_5_duplicates_and_entries_after_a_dropped_one_point_at_the_entry_itself() {
    // The first entry lacks its source and is dropped by the checks; the
    // second and third share a name: each problem names the entry as sent.
    let text = "config-version = 0\n[server]\napi_key = \"k\"\n\
        [[local_model]]\nname = \"gone\"\n\
        [[local_model]]\nname = \"x\"\nsource = \"C:/m/a.gguf\"\n\
        [[local_model]]\nname = \"x\"\nsource = \"C:/m/b.gguf\"\n\
        extra_args = [\"--lora\", \"C:/x/.unsloth/a.gguf\"]\n\
        chat_template_file = \"C:/x/.unsloth/t.jinja\"\n\
        multimodal_projector = { source = \"C:/m/p.gguf\", sha256 = \"abc\" }\n\
        [[endpoint]]\nid = \"\"\n[[endpoint]]\nid = \"e\"\n[[endpoint]]\nid = \"e\"\n\
        [[alias]]\nname = \"a\"\nmodel = \"x\"\n[[alias]]\nname = \"a\"\nmodel = \"x\"\n\
        [[profile]]\nname = \"p\"\nmodels = []\n[[profile]]\nname = \"p\"\nmodels = []\n";
    let found = listed(text);
    for (start, pointer) in [
        (
            "local_model \"gone\": source",
            "/config/local_model/0/source",
        ),
        ("model name \"x\"", "/config/local_model/2/name"),
        (
            "local_model \"x\": llama-server flag '--lora'",
            "/config/local_model/2/extra_args",
        ),
        (
            "model \"x\": chat_template_file",
            "/config/local_model/2/chat_template_file",
        ),
        (
            "local_model \"x\": multimodal_projector: sha256",
            "/config/local_model/2/multimodal_projector/sha256",
        ),
        ("an [[endpoint]] has an empty id", "/config/endpoint/0/id"),
        ("endpoint id \"e\"", "/config/endpoint/2/id"),
        ("Alias 'a' is defined twice", "/config/alias/1/name"),
        ("profile name \"p\"", "/config/profile/1/name"),
    ] {
        assert_eq!(pointer_of(&found, start), pointer, "{start}");
    }
}

#[test]
fn e1_5_stars_written_as_a_key_point_at_the_key() {
    let text = "[[endpoint]]\nid = \"a\"\n[[endpoint]]\nid = \"a\"\napi_key = \"***\"\n";
    let table: toml::Table = text.parse().unwrap();
    let listed = crate::settings::stage::star_keys(&table).listed(Some("/config"));
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].pointer, "/config/endpoint/1/api_key");
}
