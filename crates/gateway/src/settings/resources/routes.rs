//! The settings section routes (E-1.7): `GET`, `PUT` and `PATCH
//! /admin/settings/{section}`. This computer only, with the key or the
//! sign-in cookie (S-3.4); the cross-site check covers the writes (S-3.18)
//! and the body is read as every route reads one (415, 413, 408). A read
//! runs under the edit lock within its time limit, a write as every
//! staging write does (`crate::settings::stage::routes::write`). An
//! unknown section is 404 `settings_section_not_found` before anything
//! else.

use crate::http::Gate;
use crate::http::body::read_json;
use crate::http::error::ApiError;
use crate::http::registry::Access;
use crate::http::registry::Params;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Applies;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::RequestBody;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::piece;
use crate::http::registry::operation::schema;
use crate::settings::resources as sections;
use crate::settings::resources::SectionEntry;
use crate::settings::resources::asked;
use crate::settings::resources::body_of;
use crate::settings::resources::current;
use crate::settings::resources::object_body;
use crate::settings::resources::resource_dtos;
use crate::settings::revision;
use crate::settings::stage as dry_run;
use crate::settings::stage::DryRunAnswer;
use crate::settings::stage::review;
use crate::settings::stage::review::By;
use crate::settings::stage::routes::Done;
use crate::settings::stage::routes::Outcome;
use crate::settings::stage::routes::late;
use crate::settings::stage::routes::ok;
use crate::settings::stage::routes::pending_error;
use crate::settings::stage::routes::server_error;
use crate::settings::stage::routes::staging_write;
use crate::settings::stage::routes::texts;
use crate::settings::view::Staging;
use crate::settings::view::View;
use axum::extract::Request;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
/// The words for one section's path (E-2.2).
const SECTION_PATH: &[Parameter] = &[piece(
    "section",
    "One of: server, timeouts, local, downloads, hf, ui, stt or tools.web_search.",
    "server",
)];

/// How long a read may take, waiting for an edit included.
const DISK_WAIT: Duration = Duration::from_secs(10);

/// What the section's writes stage: they change the settings, so a
/// restart may be needed for some.
const WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: true,
    destructive: false,
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static GET: Route = Route {
    method: "GET",
    pattern: "/admin/settings/{section}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_section,
    lists_problems: true,
    doc: Operation {
        id: "get_settings_section",
        description: "Reads one settings section: server, timeouts, local, downloads, hf, ui, stt or tools.web_search. \
            Each setting comes as get_config gives it (its value in effect, default, source, when a change takes effect and whether it can be changed; a key only as status and hint), with staged, the staged value, when a staged edit changes it. \
            It also gives the settings' revision (also in ETag), which a write sends back. It changes nothing; an unknown section is 404 settings_section_not_found.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: SECTION_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The section's settings.",
            content: Content::Json {
                schema: schema::<SectionAnswer>,
                example: include_str!("../examples/get_settings_section.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PUT: Route = Route {
    method: "PUT",
    pattern: "/admin/settings/{section}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: put_section,
    lists_problems: true,
    doc: Operation {
        id: "replace_settings_section",
        description: "Stages one settings section replaced whole, on top of the staged edit when there is one: a setting left out returns to its default, except those only a hand edit may change, which keep their value. \
            A key sent as \"***\" keeps the current one, other text is a new key saved encrypted, and null or leaving it out removes it; text holding a ${...} reference, anywhere in it, may only be sent back unchanged where it already is (one can only be added by editing gateway.toml). \
            Every check of stage_config is made and a refusal stages nothing; nothing takes effect until apply_staged_config. \
            Send the revision you read (?revision= or If-Match); with ?dry_run=true it stages nothing and answers the changes the review would then show. To change a few settings only, use update_settings_section.",
        tag: Tag::Settings,
        marks: WRITE_MARKS,
        path: SECTION_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<SectionValues>,
            example: include_str!("../examples/replace_settings_section-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The section as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<SectionResult>,
                example: include_str!("../examples/replace_settings_section.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PATCH: Route = Route {
    method: "PATCH",
    pattern: "/admin/settings/{section}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: patch_section,
    lists_problems: true,
    doc: Operation {
        id: "update_settings_section",
        description: "Stages a change to some settings of one section, on top of the staged edit when there is one, as a JSON merge patch: a setting left out is unchanged, one set to null returns to its default. \
            A key sent as \"***\" is kept, other text is a new key saved encrypted, null removes it; text holding a ${...} reference, anywhere in it, may only be sent back unchanged where it already is (one can only be added by editing gateway.toml), and settings only a hand edit may change are refused. \
            Every check of stage_config is made and a refusal stages nothing; nothing takes effect until apply_staged_config. \
            Send the revision you read (?revision= or If-Match); with ?dry_run=true it stages nothing and answers the changes the review would then show.",
        tag: Tag::Settings,
        marks: WRITE_MARKS,
        path: SECTION_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<SectionValues>,
            example: include_str!("../examples/update_settings_section-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The section as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<SectionResult>,
                example: include_str!("../examples/update_settings_section.json"),
            },
        }],
    },
};

resource_dtos! {
    /// A section's settings sent to `PUT` or `PATCH` (E-1.7), for the OpenAPI
    /// document only: the routes read the body themselves.
    values pub(crate) SectionValues(
        "SettingsSectionValues",
        "The section's settings by key, as get_config's config has them under the section (a key as \"***\", a new key's text or null)."
    );
}

/// `GET /admin/settings/{section}`'s answer (E-1.7).
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "SettingsSection")]
pub(crate) struct SectionAnswer {
    /// The settings' revision (E-1.1), also in `ETag`.
    revision: String,
    /// The section.
    section: String,
    /// Each setting of the section, by its key.
    settings: BTreeMap<String, SectionEntry>,
}

/// A section write's answer (E-1.6, E-1.7): the staged files and the
/// section as it now reads.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SettingsSectionStaged")]
pub(crate) struct SectionStaged {
    /// Each staged file written.
    staged: Vec<String>,
    /// The section as it now reads, with the revision after the write.
    #[serde(flatten)]
    section: SectionAnswer,
}

resource_dtos! {
    /// A section write's answers, for the OpenAPI document only.
    result pub(crate) SectionResult("SettingsSectionResult", /// The section is staged.
        Staged(SectionStaged));
}

/// The section `request` names.
fn section_of(request: &Request) -> Result<&'static str, ApiError> {
    let name = request
        .extensions()
        .get::<Params>()
        .and_then(|params| params.get("section"))
        .unwrap_or_default();
    sections::known(name)
}

/// The section `section` as it reads now: the revision first, then the
/// content (E-1.2), each setting with the staged value from the review.
fn answer(
    view: &View,
    staging: &Staging,
    running_profile: Option<&str>,
    section: &str,
) -> Result<SectionAnswer, String> {
    let pending = review::pending_now(view, staging, running_profile, &|| {})?;
    let settings = view.report().settings(&|name| std::env::var_os(name));
    Ok(SectionAnswer {
        revision: pending.revision,
        section: section.to_owned(),
        settings: sections::entries(section, &settings, &pending.changes),
    })
}

/// `GET /admin/settings/{section}` (E-1.7).
fn get_section(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let section = match section_of(&request) {
            Ok(section) => section,
            Err(error) => return error.into_response(),
        };
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return crate::settings::stage::routes::not_set_up();
        };
        let running_profile = gate.profiles.running().map(str::to_owned);
        let work = {
            let view = Arc::clone(&view);
            move || {
                view.notice_hand_edits();
                answer(&view, &staging, running_profile.as_deref(), section)
            }
        };
        match view.edits().run(DISK_WAIT, work).await {
            Ok(Ok(found)) => {
                let tag = found.revision.clone();
                revision::with_etag(ok(&found), &tag)
            }
            Ok(Err(reason)) => pending_error(&reason),
            Err(why) => late("reading the settings section", &why),
        }
    })
}

/// How a write changes the section.
#[derive(Clone, Copy)]
enum How {
    /// `PUT`: replaced whole.
    Replace,
    /// `PATCH`: a merge patch.
    Patch,
}

/// `PUT /admin/settings/{section}` (E-1.7).
fn put_section(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(write_section(gate, request, How::Replace))
}

/// `PATCH /admin/settings/{section}` (E-1.7).
fn patch_section(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(write_section(gate, request, How::Patch))
}

/// A section write (E-1.6, E-1.7): the section, the revision and the body
/// checked first, then staged as every staging write is.
async fn write_section(gate: Arc<Gate>, request: Request, how: How) -> Response {
    let section = match section_of(&request) {
        Ok(section) => section,
        Err(error) => return error.into_response(),
    };
    let (parts, body) = request.into_parts();
    let caller = By::of(&parts.extensions);
    let asked = match asked(&parts) {
        Ok(asked) => asked,
        Err(error) => return error.structured().into_response(),
    };
    let sent = match read_json(&parts, body).await {
        Ok(bytes) => object_body(&bytes, "the section's settings"),
        Err(error) => Err(error),
    };
    let sent = match sent {
        Ok(sent) => sent,
        Err(error) => return error.structured().into_response(),
    };
    let make = move |view: &View, staging: &Staging| {
        let mut doc = current(view.settings_file(), &staging.store).map_err(|reason| {
            tracing::error!("the settings cannot be read for a section write: {reason}");
            ApiError::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                crate::http::error::ErrorType::Server,
                "config_read_error",
                "the settings file cannot be read; the Gateway's log says why",
            )
        })?;
        match how {
            How::Replace => sections::replace(&mut doc, section, sent),
            How::Patch => sections::patch(&mut doc, section, &Value::Object(sent)),
        }
        Ok(body_of(&doc))
    };
    let after = move |view: &View, staging: &Staging, running: Option<&str>| {
        answer(view, staging, running, section)
    };
    match staging_write(&gate, (asked, caller), make, after).await {
        Ok(Done {
            outcome: Outcome::Staged(staged, _),
            after: Some(Ok(section)),
            ..
        }) => {
            tracing::info!("staged a settings edit");
            ok(&SectionStaged {
                staged: texts(staged),
                section,
            })
        }
        Ok(Done {
            outcome: Outcome::Staged(..),
            after: Some(Err(reason)),
            ..
        }) => pending_error(&reason),
        Ok(Done {
            outcome: Outcome::Staged(..),
            after: None,
            ..
        }) => server_error(
            "config_write_error",
            "a section write staged without its answer",
            "the edit was staged; read the section again",
        ),
        Ok(Done {
            outcome: Outcome::DryRun(run),
            revision,
            ..
        }) => ok(&DryRunAnswer {
            dry_run: true,
            revision,
            changes: run.changes,
            restart_required: run.restart_required,
            imported: None,
        }),
        Err(failed) => failed
            .repointed(&sections::pointer(section))
            .into_response(),
    }
}

use crate::settings::resources::aliases::AliasValues;
use crate::settings::resources::aliases::ListAnswer;
use crate::settings::resources::aliases::OneAnswer;
use crate::settings::resources::aliases::RemoveResult;
use crate::settings::resources::aliases::StagedAnswer;
use crate::settings::resources::aliases::WriteResult;
use crate::settings::resources::named::staging_words;
/// The words for one alias's path (E-2.2).
const ALIAS_ONE_PATH: &[Parameter] = &[piece(
    "name",
    "The alias's name, as list_aliases gives it; spaces and letter case are ignored.",
    "code",
)];

/// The list's path.
const ALIAS_LIST: &str = "/admin/aliases";

/// One alias's path.
const ALIAS_ONE: &str = "/admin/aliases/{name}";

/// What the writes stage: aliases take effect at the apply (S-9.12).
const ALIAS_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: false,
    destructive: false,
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LIST_ALIASES: Route = Route {
    method: "GET",
    pattern: ALIAS_LIST,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: crate::settings::resources::aliases::list,
    lists_problems: true,
    doc: Operation {
        id: "list_aliases",
        description: "Lists the aliases ([[alias]]: extra names for models) in file order, each as it will be once the staged edit is applied, with pending: added, changed or removed against what runs now, or null. \
            An alias the staged edit removes is listed last, as removed. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The aliases.",
            content: Content::Json {
                schema: schema::<ListAnswer>,
                example: include_str!("../examples/list_aliases.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ADD_ALIAS: Route = Route {
    method: "POST",
    pattern: ALIAS_LIST,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::aliases::post,
    lists_problems: true,
    doc: Operation {
        id: "add_alias",
        description: concat!(
            "Stages a new alias, its name and the model it stands for in the body, at the end of the list, on top of the staged edit when there is one. \
             A name an alias already has (spaces and letter case ignored) is 409 alias_exists; a name a model has is refused by the alias checks. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: ALIAS_WRITE_MARKS,
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<AliasValues>,
            example: include_str!("../examples/add_alias-request.json"),
        }),
        answers: &[
            Answer {
                status: 201,
                description: "The alias is staged.",
                content: Content::Json {
                    schema: schema::<StagedAnswer>,
                    example: include_str!("../examples/add_alias.json"),
                },
            },
            Answer {
                status: 200,
                description: "A dry run: nothing is staged; what the review would then show.",
                content: Content::Json {
                    schema: schema::<DryRunAnswer>,
                    example: include_str!("../examples/add_alias-dry_run.json"),
                },
            },
        ],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static GET_ALIAS: Route = Route {
    method: "GET",
    pattern: ALIAS_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: crate::settings::resources::aliases::get,
    lists_problems: true,
    doc: Operation {
        id: "get_alias",
        description: "Reads one alias, named in the path (spaces and letter case ignored), as it will be once the staged edit is applied, with pending, and running, the alias as in effect now (null when it does not run). \
            An alias the staged edit removes can still be read; no such alias is 404 alias_not_found. \
            It also gives the settings' revision (also in ETag) and changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: ALIAS_ONE_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The alias.",
            content: Content::Json {
                schema: schema::<OneAnswer>,
                example: include_str!("../examples/get_alias.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REPLACE_ALIAS: Route = Route {
    method: "PUT",
    pattern: ALIAS_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::aliases::put,
    lists_problems: true,
    doc: Operation {
        id: "replace_alias",
        description: concat!(
            "Stages the alias the path names replaced whole, on top of the staged edit when there is one. \
             A name in the body must be the alias's own (400 otherwise: aliases are not renamed; add a new one and remove this one); no such alias is 404 alias_not_found. ",
            staging_words!(),
            " To change a few keys only, use update_alias."
        ),
        tag: Tag::Settings,
        marks: ALIAS_WRITE_MARKS,
        path: ALIAS_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<AliasValues>,
            example: include_str!("../examples/replace_alias-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The alias as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<WriteResult>,
                example: include_str!("../examples/replace_alias.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static UPDATE_ALIAS: Route = Route {
    method: "PATCH",
    pattern: ALIAS_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::aliases::patch,
    lists_problems: true,
    doc: Operation {
        id: "update_alias",
        description: concat!(
            "Stages a change to some keys of the alias the path names, on top of the staged edit when there is one, as a JSON merge patch: a key left out is unchanged, one set to null is removed. \
             A name in the patch must be the alias's own (400 otherwise); no such alias is 404 alias_not_found. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: ALIAS_WRITE_MARKS,
        path: ALIAS_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<AliasValues>,
            example: include_str!("../examples/update_alias-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The alias as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<WriteResult>,
                example: include_str!("../examples/update_alias.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REMOVE_ALIAS: Route = Route {
    method: "DELETE",
    pattern: ALIAS_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::aliases::delete,
    lists_problems: true,
    doc: Operation {
        id: "remove_alias",
        description: concat!(
            "Stages the removal of the alias the path names, on top of the staged edit when there is one; the model it stands for is untouched. No such alias is 404 alias_not_found. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: ALIAS_WRITE_MARKS,
        path: ALIAS_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What is staged as removed, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<RemoveResult>,
                example: include_str!("../examples/remove_alias.json"),
            },
        }],
    },
};

use crate::settings::resources::profiles::ProfileValues;
/// The words for one profile's path (E-2.2).
const PROFILE_ONE_PATH: &[Parameter] = &[piece(
    "name",
    "The profile's name, exactly as list_profiles gives it.",
    "work",
)];

/// The path `POST` adds to (whose `GET` is the contract's list, C-7.1).
const PROFILE_LIST: &str = "/admin/profiles";

/// One profile's path.
const PROFILE_ONE: &str = "/admin/profiles/{name}";

/// What the writes stage: a change to the running profile takes effect at
/// the next start (S-2.9).
const PROFILE_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: true,
    destructive: false,
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ADD_PROFILE: Route = Route {
    method: "POST",
    pattern: PROFILE_LIST,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::profiles::post,
    lists_problems: true,
    doc: Operation {
        id: "add_profile",
        description: concat!(
            "Stages a new profile, its name and the models it loads at start-up in the body, at the end of the list, on top of the staged edit when there is one. \
             A name a profile already has (exactly) is 409 profile_exists. To choose the profile the next start uses, use switch_profile. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: PROFILE_WRITE_MARKS,
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<ProfileValues>,
            example: include_str!("../examples/add_profile-request.json"),
        }),
        answers: &[
            Answer {
                status: 201,
                description: "The profile is staged.",
                content: Content::Json {
                    schema: schema::<crate::settings::resources::profiles::StagedAnswer>,
                    example: include_str!("../examples/add_profile.json"),
                },
            },
            Answer {
                status: 200,
                description: "A dry run: nothing is staged; what the review would then show.",
                content: Content::Json {
                    schema: schema::<DryRunAnswer>,
                    example: include_str!("../examples/add_profile-dry_run.json"),
                },
            },
        ],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static GET_PROFILE: Route = Route {
    method: "GET",
    pattern: PROFILE_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: crate::settings::resources::profiles::get,
    lists_problems: true,
    doc: Operation {
        id: "get_profile",
        description: "Reads one profile, named exactly in the path, as it will be once the staged edit is applied, with pending, and running, the profile as in effect now (null when it does not run). \
            A profile the staged edit removes can still be read; no such profile is 404 profile_not_found. \
            It also gives the settings' revision (also in ETag) and changes nothing. To list the profiles, use list_profiles.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: PROFILE_ONE_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The profile.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::profiles::OneAnswer>,
                example: include_str!("../examples/get_profile.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REPLACE_PROFILE: Route = Route {
    method: "PUT",
    pattern: PROFILE_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::profiles::put,
    lists_problems: true,
    doc: Operation {
        id: "replace_profile",
        description: concat!(
            "Stages the profile the path names replaced whole, on top of the staged edit when there is one; a change to the running profile takes effect at the next start. \
             A name in the body must be the profile's own (400 otherwise: profiles are not renamed; add a new one and remove this one); no such profile is 404 profile_not_found. ",
            staging_words!(),
            " To change a few keys only, use update_profile."
        ),
        tag: Tag::Settings,
        marks: PROFILE_WRITE_MARKS,
        path: PROFILE_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<ProfileValues>,
            example: include_str!("../examples/replace_profile-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The profile as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::profiles::WriteResult>,
                example: include_str!("../examples/replace_profile.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static UPDATE_PROFILE: Route = Route {
    method: "PATCH",
    pattern: PROFILE_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::profiles::patch,
    lists_problems: true,
    doc: Operation {
        id: "update_profile",
        description: concat!(
            "Stages a change to some keys of the profile the path names, on top of the staged edit when there is one, as a JSON merge patch: a key left out is unchanged, one set to null is removed, and models is replaced whole. \
             A name in the patch must be the profile's own (400 otherwise); no such profile is 404 profile_not_found. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: PROFILE_WRITE_MARKS,
        path: PROFILE_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<ProfileValues>,
            example: include_str!("../examples/update_profile-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The profile as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::profiles::WriteResult>,
                example: include_str!("../examples/update_profile.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REMOVE_PROFILE: Route = Route {
    method: "DELETE",
    pattern: PROFILE_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::profiles::delete,
    lists_problems: true,
    doc: Operation {
        id: "remove_profile",
        description: concat!(
            "Stages the removal of the profile the path names, on top of the staged edit when there is one; its models are untouched. \
             The saved choice of profile is left alone: when it names this one, the next start boots with no profile. No such profile is 404 profile_not_found. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: PROFILE_WRITE_MARKS,
        path: PROFILE_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What is staged as removed, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::profiles::RemoveResult>,
                example: include_str!("../examples/remove_profile.json"),
            },
        }],
    },
};

use crate::settings::resources::online_models::ModelValues;
/// The routes' path.
const ONLINE_PATH: &str = "/admin/models";

/// What the writes stage: online models take effect at the apply (S-2.9).
const ONLINE_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: false,
    destructive: false,
};

/// `?name=` on a read (E-1.9).
const ONLINE_NAME_READ: Parameter = Parameter {
    name: "name",
    description: "One entry's name, exactly as written, to read only it (with how it runs now); left out, every entry is listed.",
    required: false,
    schema: schema::<String>,
    example: "anthropic/claude-sonnet-5-5",
};

/// `?name=` on a write to one entry (E-1.9).
const ONLINE_NAME_WRITE: Parameter = Parameter {
    name: "name",
    description: "The entry's name, exactly as written.",
    required: true,
    schema: schema::<String>,
    example: "anthropic/claude-sonnet-5-5",
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ONLINE_LIST: Route = Route {
    method: "GET",
    pattern: ONLINE_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: crate::settings::resources::online_models::get,
    lists_problems: true,
    doc: Operation {
        id: "list_online_models",
        description: "Lists the online model entries ([[model]]) in file order, each as it will be once the staged edit is applied, with pending: added, changed or removed against what runs now, or null. \
            An entry the staged edit removes is listed last, as removed. \
            With ?name=, answers that one entry and running, the entry as in effect now (null when it does not run); no such entry is 404 model_entry_not_found. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Online,
        marks: Marks::READ,
        path: &[],
        query: &[ONLINE_NAME_READ],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The entries, or the one named.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::online_models::ReadAnswer>,
                example: include_str!("../examples/list_online_models.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ONLINE_ADD: Route = Route {
    method: "POST",
    pattern: ONLINE_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::online_models::post,
    lists_problems: true,
    doc: Operation {
        id: "add_online_model",
        description: concat!(
            "Stages a new online model entry, its name in the body (not ?name=), at the end of the list, on top of the staged edit when there is one; a name any model entry already has is 409 model_entry_exists. \
             To connect a provider and add its models with the cloud model sheet's details, use connect_endpoint instead. ",
            staging_words!()
        ),
        tag: Tag::Online,
        marks: ONLINE_WRITE_MARKS,
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<ModelValues>,
            example: include_str!("../examples/add_online_model-request.json"),
        }),
        answers: &[
            Answer {
                status: 201,
                description: "The entry is staged.",
                content: Content::Json {
                    schema: schema::<crate::settings::resources::online_models::StagedAnswer>,
                    example: include_str!("../examples/add_online_model.json"),
                },
            },
            Answer {
                status: 200,
                description: "A dry run: nothing is staged; what the review would then show.",
                content: Content::Json {
                    schema: schema::<DryRunAnswer>,
                    example: include_str!("../examples/add_online_model-dry_run.json"),
                },
            },
        ],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ONLINE_REPLACE: Route = Route {
    method: "PUT",
    pattern: ONLINE_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::online_models::put,
    lists_problems: true,
    doc: Operation {
        id: "replace_online_model",
        description: concat!(
            "Stages the online model entry ?name= names replaced whole, on top of the staged edit when there is one: a key left out returns to its default. \
             A name in the body must be the entry's own (400 otherwise: entries are not renamed); no such entry is 404 model_entry_not_found. ",
            staging_words!()
        ),
        tag: Tag::Online,
        marks: ONLINE_WRITE_MARKS,
        path: &[],
        query: &[ONLINE_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<ModelValues>,
            example: include_str!("../examples/replace_online_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The entry as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::online_models::WriteResult>,
                example: include_str!("../examples/replace_online_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ONLINE_UPDATE: Route = Route {
    method: "PATCH",
    pattern: ONLINE_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::online_models::patch,
    lists_problems: true,
    doc: Operation {
        id: "update_online_model",
        description: concat!(
            "Stages a change to some keys of the online model entry ?name= names, on top of the staged edit when there is one, as a JSON merge patch: a key left out is unchanged, one set to null returns to its default. \
             A name in the patch must be the entry's own (400 otherwise); no such entry is 404 model_entry_not_found. ",
            staging_words!()
        ),
        tag: Tag::Online,
        marks: ONLINE_WRITE_MARKS,
        path: &[],
        query: &[ONLINE_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<ModelValues>,
            example: include_str!("../examples/update_online_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The entry as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::online_models::WriteResult>,
                example: include_str!("../examples/update_online_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ONLINE_REMOVE: Route = Route {
    method: "DELETE",
    pattern: ONLINE_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::online_models::delete,
    lists_problems: true,
    doc: Operation {
        id: "remove_online_model",
        description: concat!(
            "Stages the removal of the online model entry ?name= names, on top of the staged edit when there is one, with every alias pointing at it; its connection is kept. \
             No such entry is 404 model_entry_not_found. ",
            staging_words!()
        ),
        tag: Tag::Online,
        marks: ONLINE_WRITE_MARKS,
        path: &[],
        query: &[ONLINE_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What is staged as removed, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::online_models::RemoveResult>,
                example: include_str!("../examples/remove_online_model.json"),
            },
        }],
    },
};

use crate::settings::resources::stt_models::SttModelValues;
/// The routes' path.
const STT_PATH: &str = "/admin/stt-models";

/// What the writes stage: speech models take effect at the next start
/// (S-2.9, S-23.5).
const STT_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: true,
    destructive: false,
};

/// `?name=` on a read (E-1.13).
const STT_NAME_READ: Parameter = Parameter {
    name: "name",
    description: "One entry's name, exactly as written, to read only it (with how it runs now); left out, every entry is listed.",
    required: false,
    schema: schema::<String>,
    example: "whisper-base-en",
};

/// `?name=` on a write to one entry (E-1.13).
const STT_NAME_WRITE: Parameter = Parameter {
    name: "name",
    description: "The entry's name, exactly as written.",
    required: true,
    schema: schema::<String>,
    example: "whisper-base-en",
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STT_LIST: Route = Route {
    method: "GET",
    pattern: STT_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: crate::settings::resources::stt_models::get,
    lists_problems: true,
    doc: Operation {
        id: "list_stt_models",
        description: "Lists the live transcription model entries ([[stt_model]]) in file order, each as it will be once the staged edit is applied, with pending: added, changed or removed against what runs now, or null. \
            An entry the staged edit removes is listed last, as removed. \
            With ?name=, answers that one entry and running, the entry as in effect now (null when it does not run); no such entry is 404 stt_model_not_found. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Search,
        marks: Marks::READ,
        path: &[],
        query: &[STT_NAME_READ],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The entries, or the one named.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::stt_models::ReadAnswer>,
                example: include_str!("../examples/list_stt_models.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STT_ADD: Route = Route {
    method: "POST",
    pattern: STT_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::stt_models::post,
    lists_problems: true,
    doc: Operation {
        id: "add_stt_model",
        description: concat!(
            "Stages a new live transcription model entry, its name in the body (not ?name=), at the end of the list, on top of the staged edit when there is one; a name any model entry already has is 409 stt_model_exists. ",
            staging_words!()
        ),
        tag: Tag::Search,
        marks: STT_WRITE_MARKS,
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<SttModelValues>,
            example: include_str!("../examples/add_stt_model-request.json"),
        }),
        answers: &[
            Answer {
                status: 201,
                description: "The entry is staged.",
                content: Content::Json {
                    schema: schema::<crate::settings::resources::stt_models::StagedAnswer>,
                    example: include_str!("../examples/add_stt_model.json"),
                },
            },
            Answer {
                status: 200,
                description: "A dry run: nothing is staged; what the review would then show.",
                content: Content::Json {
                    schema: schema::<DryRunAnswer>,
                    example: include_str!("../examples/add_stt_model-dry_run.json"),
                },
            },
        ],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STT_REPLACE: Route = Route {
    method: "PUT",
    pattern: STT_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::stt_models::put,
    lists_problems: true,
    doc: Operation {
        id: "replace_stt_model",
        description: concat!(
            "Stages the live transcription model entry ?name= names replaced whole, on top of the staged edit when there is one: a key left out returns to its default. \
             A name in the body must be the entry's own (400 otherwise: entries are not renamed); no such entry is 404 stt_model_not_found. ",
            staging_words!()
        ),
        tag: Tag::Search,
        marks: STT_WRITE_MARKS,
        path: &[],
        query: &[STT_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<SttModelValues>,
            example: include_str!("../examples/replace_stt_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The entry as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::stt_models::WriteResult>,
                example: include_str!("../examples/replace_stt_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STT_UPDATE: Route = Route {
    method: "PATCH",
    pattern: STT_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::stt_models::patch,
    lists_problems: true,
    doc: Operation {
        id: "update_stt_model",
        description: concat!(
            "Stages a change to some keys of the live transcription model entry ?name= names, on top of the staged edit when there is one, as a JSON merge patch: a key left out is unchanged, one set to null returns to its default. \
             A name in the patch must be the entry's own (400 otherwise); no such entry is 404 stt_model_not_found. ",
            staging_words!()
        ),
        tag: Tag::Search,
        marks: STT_WRITE_MARKS,
        path: &[],
        query: &[STT_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<SttModelValues>,
            example: include_str!("../examples/update_stt_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The entry as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::stt_models::WriteResult>,
                example: include_str!("../examples/update_stt_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STT_REMOVE: Route = Route {
    method: "DELETE",
    pattern: STT_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::stt_models::delete,
    lists_problems: true,
    doc: Operation {
        id: "remove_stt_model",
        description: concat!(
            "Stages the removal of the live transcription model entry ?name= names, on top of the staged edit when there is one, with its name from every profile's models; a profile left with a final speech model and no interim one is refused (422 config_write_rejected), so remove the final one first. \
             No such entry is 404 stt_model_not_found. ",
            staging_words!()
        ),
        tag: Tag::Search,
        marks: STT_WRITE_MARKS,
        path: &[],
        query: &[STT_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What is staged as removed, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::stt_models::RemoveResult>,
                example: include_str!("../examples/remove_stt_model.json"),
            },
        }],
    },
};

use crate::settings::resources::local_models::EntryValues;
use crate::settings::resources::local_models::listing;
use crate::settings::resources::local_models::not_found;
use crate::settings::resources::local_models::one;
use crate::settings::stage::review::Change;
use crate::settings::view as config;
use axum::http::request::Parts;
use serde_json::Map;
/// How long a read may take, waiting for an edit included.
const LOCAL_DISK_WAIT: Duration = Duration::from_secs(10);

/// The routes' path.
const LOCAL_PATH: &str = "/admin/local-models";

/// What the writes stage: they change the settings, and a model's `env`
/// takes effect only at the next start.
const LOCAL_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: true,
    destructive: false,
};

/// `?name=` on a read (E-1.8).
const LOCAL_NAME_READ: Parameter = Parameter {
    name: "name",
    description: "One entry's name, exactly as written, to read only it (with how it runs now); left out, every entry is listed.",
    required: false,
    schema: schema::<String>,
    example: "qwen3-4b",
};

/// `?name=` on a write to one entry (E-1.8).
const LOCAL_NAME_WRITE: Parameter = Parameter {
    name: "name",
    description: "The entry's name, exactly as written.",
    required: true,
    schema: schema::<String>,
    example: "qwen3-4b",
};

/// The OpenAPI document's description of a staging write's revision and
/// dry run, shared by the writes.
macro_rules! staging_words {
    () => {
        "Every check of stage_config is made and a refusal stages nothing; nothing takes effect until apply_staged_config. \
         Send the revision you read (?revision= or If-Match); with ?dry_run=true it stages nothing and answers the changes the review would then show."
    };
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LOCAL_GET: Route = Route {
    method: "GET",
    pattern: LOCAL_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_models,
    lists_problems: true,
    doc: Operation {
        id: "list_local_models",
        description: "Lists the local model entries ([[local_model]]) in file order, each as it will be once the staged edit is applied (env values as \"***\"), with pending: added, changed or removed against what runs now, or null. \
            An entry the staged edit removes is listed last, as removed. Models found on disk without an entry are listed by list_library, not here. \
            With ?name=, answers that one entry and running, the entry as in effect now (null when it does not run); no such entry is 404 local_model_not_found. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[LOCAL_NAME_READ],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The entries, or the one named.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::local_models::ReadAnswer>,
                example: include_str!("../examples/list_local_models.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LOCAL_POST: Route = Route {
    method: "POST",
    pattern: LOCAL_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::local_models::post_model,
    lists_problems: true,
    doc: Operation {
        id: "add_local_model",
        description: concat!(
            "Stages a new local model entry, its name in the body (not ?name=), at the end of the list, on top of the staged edit when there is one. \
             A name any model entry already has is 409 local_model_exists. \
             For a model found on disk without an entry (named exactly as list_library names it) the entry also gets context 32768 and cache_type_k and cache_type_v q8_0 unless sent, and its source (org/repo:QUANT or its file) when none is sent. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: LOCAL_WRITE_MARKS,
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<EntryValues>,
            example: include_str!("../examples/add_local_model-request.json"),
        }),
        answers: &[
            Answer {
                status: 201,
                description: "The entry is staged.",
                content: Content::Json {
                    schema: schema::<crate::settings::resources::local_models::StagedAnswer>,
                    example: include_str!("../examples/add_local_model.json"),
                },
            },
            Answer {
                status: 200,
                description: "A dry run: nothing is staged; what the review would then show.",
                content: Content::Json {
                    schema: schema::<DryRunAnswer>,
                    example: include_str!("../examples/add_local_model-dry_run.json"),
                },
            },
        ],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LOCAL_PUT: Route = Route {
    method: "PUT",
    pattern: LOCAL_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::local_models::put_model,
    lists_problems: true,
    doc: Operation {
        id: "replace_local_model",
        description: concat!(
            "Stages the local model entry ?name= names replaced whole, on top of the staged edit when there is one: a key left out returns to its default, except env, which only a hand edit changes and is kept. \
             A name in the body must be the entry's own (400 otherwise: entries are not renamed); no such entry is 404 local_model_not_found. ",
            staging_words!(),
            " To change a few keys only, use update_local_model."
        ),
        tag: Tag::Settings,
        marks: LOCAL_WRITE_MARKS,
        path: &[],
        query: &[LOCAL_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<EntryValues>,
            example: include_str!("../examples/replace_local_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The entry as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::local_models::WriteResult>,
                example: include_str!("../examples/replace_local_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LOCAL_PATCH: Route = Route {
    method: "PATCH",
    pattern: LOCAL_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::local_models::patch_model,
    lists_problems: true,
    doc: Operation {
        id: "update_local_model",
        description: concat!(
            "Stages a change to some keys of the local model entry ?name= names, on top of the staged edit when there is one, as a JSON merge patch: a key left out is unchanged, one set to null returns to its default. \
             A name in the patch must be the entry's own (400 otherwise); no such entry is 404 local_model_not_found; env only a hand edit changes. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: LOCAL_WRITE_MARKS,
        path: &[],
        query: &[LOCAL_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<EntryValues>,
            example: include_str!("../examples/update_local_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The entry as staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::local_models::WriteResult>,
                example: include_str!("../examples/update_local_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LOCAL_DELETE: Route = Route {
    method: "DELETE",
    pattern: LOCAL_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::local_models::delete_model,
    lists_problems: true,
    doc: Operation {
        id: "remove_local_model",
        description: concat!(
            "Stages the removal of the local model entry ?name= names, on top of the staged edit when there is one, with its name from every profile's models and every alias pointing at it; anything else left broken is refused. \
             It never deletes the model's files; a loaded model is unloaded at the apply once it answers nothing. No such entry is 404 local_model_not_found. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: LOCAL_WRITE_MARKS,
        path: &[],
        query: &[LOCAL_NAME_WRITE, revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What is staged as removed, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::local_models::RemoveResult>,
                example: include_str!("../examples/remove_local_model.json"),
            },
        }],
    },
};

/// The settings as they read now: the revision first, then the content
/// (E-1.2).
pub(crate) struct Now {
    /// The revision (E-1.1).
    pub(crate) revision: String,
    /// The settings as they will be (the staged edit, else the file).
    pub(crate) current: Map<String, Value>,
    /// The settings file running.
    pub(crate) running: Map<String, Value>,
    /// The rows from what runs to `current`.
    pub(crate) rows: Vec<Change>,
}

/// The settings as they read now, with the profile `running_profile`
/// running; why, when a file cannot be read.
pub(crate) fn now(
    view: &View,
    staging: &Staging,
    running_profile: Option<&str>,
) -> Result<Now, String> {
    let revision = view.revision();
    let current = current(view.settings_file(), &staging.store)?;
    let rows = review::rows_now(view, staging, running_profile)?;
    let live = staging.live.get();
    let running = config::object(live.written.table(), &|text| text.to_owned());
    Ok(Now {
        revision,
        current,
        running,
        rows,
    })
}

/// The `?name=` of `parts`: `None` when there is none.
///
/// # Errors
///
/// 400 `malformed_request` when it is not UTF-8 once decoded.
pub(crate) fn name_asked(parts: &Parts) -> Result<Option<String>, ApiError> {
    name_in_query(parts.uri.query().unwrap_or_default())
}

/// The `?name=` of the query `query`: `None` when there is none.
///
/// # Errors
///
/// 400 `malformed_request` when it is not UTF-8 once decoded.
pub(crate) fn name_in_query(query: &str) -> Result<Option<String>, ApiError> {
    let given = query.split('&').any(|field| {
        let key = field.split_once('=').map_or(field, |(key, _)| key);
        crate::auth::decode(key).as_deref() == Some("name")
    });
    match crate::auth::query_value(query, "name") {
        Some(name) => Ok(Some(name)),
        None if given => Err(ApiError::malformed("name is not valid text").structured()),
        None => Ok(None),
    }
}

/// `GET /admin/local-models`, with or without `?name=` (E-1.8).
fn get_models(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, _) = request.into_parts();
        let name = match name_asked(&parts) {
            Ok(name) => name,
            Err(error) => return error.into_response(),
        };
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return crate::settings::stage::routes::not_set_up();
        };
        let running_profile = gate.profiles.running().map(str::to_owned);
        let work = {
            let view = Arc::clone(&view);
            move || {
                view.notice_hand_edits();
                now(&view, &staging, running_profile.as_deref())
            }
        };
        let read = match view.edits().run(LOCAL_DISK_WAIT, work).await {
            Ok(Ok(read)) => read,
            Ok(Err(reason)) => return pending_error(&reason),
            Err(why) => return late("reading the local model entries", &why),
        };
        let tag = read.revision.clone();
        let answer = match name {
            None => ok(&crate::settings::resources::local_models::ReadAnswer::List(
                crate::settings::resources::local_models::ListAnswer {
                    revision: read.revision,
                    local_models: listing(&read.current, &read.running, &read.rows),
                },
            )),
            Some(name) => match one(&read.current, &read.running, &read.rows, &name) {
                Some((local_model, running)) => {
                    ok(&crate::settings::resources::local_models::ReadAnswer::One(
                        crate::settings::resources::local_models::OneAnswer {
                            revision: read.revision,
                            local_model,
                            running,
                        },
                    ))
                }
                None => return not_found(&name).into_response(),
            },
        };
        revision::with_etag(answer, &tag)
    })
}

use crate::http::error::ErrorType;
use crate::settings::resources::endpoints as keys;
use crate::settings::resources::endpoints::BUILT_IN;
use crate::settings::resources::endpoints::ConnectAnswer;
use crate::settings::resources::endpoints::ConnectBody;
use crate::settings::resources::endpoints::ConnectResult;
use crate::settings::resources::endpoints::Connected;
use crate::settings::resources::endpoints::DisconnectAnswer;
use crate::settings::resources::endpoints::DisconnectResult;
use crate::settings::resources::endpoints::Given;
use crate::settings::resources::endpoints::KeyNow;
use crate::settings::resources::endpoints::Removed;
use crate::settings::resources::endpoints::RemovedView;
use crate::settings::resources::endpoints::connect;
use crate::settings::resources::endpoints::connect_body;
use crate::settings::resources::endpoints::disconnect;
use crate::settings::resources::endpoints::in_effect;
use crate::settings::resources::endpoints::staged_view;
use crate::settings::resources::endpoints::var;
use crate::settings::stage::routes::not_set_up;
use std::sync::OnceLock;
/// The words for one connection's path (E-2.2), also used by `one`'s routes.
pub(crate) const ID_PATH: &[Parameter] = &[piece(
    "id",
    "The provider connection's `id`, as list_endpoints gives it.",
    "openai",
)];

/// How long the list may take, waiting for an edit included.
const ENDPOINTS_DISK_WAIT: Duration = Duration::from_secs(10);

/// What the writes stage: connections take effect at the apply (S-2.9).
const ENDPOINTS_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: false,
    destructive: false,
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ENDPOINTS_LIST: Route = Route {
    method: "GET",
    pattern: "/admin/endpoints",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: list,
    lists_problems: true,
    doc: Operation {
        id: "list_endpoints",
        description: "Lists the online provider connections in effect ([[endpoint]]), by id, each with its protocol, address, the online models it serves and its key only as status (set, missing or reenter) and hint, never the key itself. \
            supported is the built-in list of providers that connect_endpoint can connect with only a key. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Online,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The connections in effect.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::endpoints::ListAnswer>,
                example: include_str!("../examples/list_endpoints.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static CONNECT: Route = Route {
    method: "POST",
    pattern: "/admin/endpoints/{id}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: post,
    lists_problems: true,
    doc: Operation {
        id: "connect_endpoint",
        description: concat!(
            "Stages a provider connection, or new models on one, on top of the staged edit when there is one; the address is base_url when sent, else the connection's own, else the built-in list's (list_endpoints' supported); addresses on this computer or the home network can only be written in gateway.toml by hand. \
             api_key is a new key, saved encrypted; without one the current key is kept, except when the address changes, which clears it. \
             Each model is named <id>/<upstream> and served by this connection; its missing keys come from the cloud model sheet, and it needs a context from the item or the sheet. ",
            staging_words!()
        ),
        tag: Tag::Online,
        marks: ENDPOINTS_WRITE_MARKS,
        path: ID_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<ConnectBody>,
            example: include_str!("../examples/connect_endpoint-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The connection as it will be once applied, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<ConnectResult>,
                example: include_str!("../examples/connect_endpoint.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static DISCONNECT: Route = Route {
    method: "DELETE",
    pattern: "/admin/endpoints/{id}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: delete,
    lists_problems: true,
    doc: Operation {
        id: "disconnect_endpoint",
        description: concat!(
            "Stages the removal of a provider connection, on top of the staged edit when there is one: its entry and saved key, every online model only it serves (a model that names other connections keeps them) and every alias naming a removed model. \
             No such connection is 404 endpoint_not_found. ",
            staging_words!()
        ),
        tag: Tag::Online,
        marks: ENDPOINTS_WRITE_MARKS,
        path: ID_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What the removal staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<DisconnectResult>,
                example: include_str!("../examples/disconnect_endpoint.json"),
            },
        }],
    },
};

/// `GET /admin/endpoints` (S-16.26).
fn list(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        let work = {
            let view = Arc::clone(&view);
            move || {
                view.notice_hand_edits();
                let revision = view.revision();
                let endpoints = in_effect(&staging.live.get());
                crate::settings::resources::endpoints::ListAnswer {
                    revision,
                    supported: BUILT_IN
                        .iter()
                        .map(|(id, protocol, _)| ((*id).to_owned(), (*protocol).to_owned()))
                        .collect(),
                    endpoints,
                }
            }
        };
        match view.edits().run(ENDPOINTS_DISK_WAIT, work).await {
            Ok(answer) => {
                let tag = answer.revision.clone();
                revision::with_etag(ok(&answer), &tag)
            }
            Err(why) => late("reading the endpoints", &why),
        }
    })
}

/// The `{id}` of the path, decoded.
pub(crate) fn id_of(request: &Request) -> Result<String, ApiError> {
    let raw = request
        .extensions()
        .get::<Params>()
        .and_then(|params| params.get("id"))
        .unwrap_or_default();
    crate::auth::decode(&raw.replace('+', "%2B"))
        .ok_or_else(|| ApiError::malformed("the id in the path is not valid text").structured())
}

/// Why the settings cannot be read for a write (logged; never a value).
pub(crate) fn read_error(reason: &str) -> ApiError {
    tracing::error!("the settings cannot be read for an endpoint write: {reason}");
    ApiError::new(
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        "config_read_error",
        "the settings file cannot be read; the Gateway's log says why",
    )
}

/// The file on disk as `GET /admin/config` shows it.
pub(crate) fn on_disk(view: &View, staging: &Staging) -> Result<Map<String, Value>, ApiError> {
    let saved: Vec<String> = staging
        .store
        .raw()
        .unwrap_or_default()
        .iter()
        .map(|raw| raw.setting().to_owned())
        .collect();
    config::read(view.settings_file(), &saved).map_err(|why| read_error(&why))
}

/// A staged refusal's pointer moved into the connect's body (E-1.5): the
/// connection's address and key to `/base_url` and `/api_key`, a new model
/// to its item; anything else is about the request as a whole.
fn moved(pointer: &str, connected: Option<&Connected>) -> String {
    let Some(connected) = connected else {
        return String::new();
    };
    let endpoint = format!("/config/endpoint/{}/", connected.endpoint);
    if let Some(key) = pointer.strip_prefix(&endpoint)
        && matches!(key, "base_url" | "api_key")
    {
        return format!("/{key}");
    }
    connected
        .models
        .iter()
        .find(|(at, _)| {
            let place = format!("/config/model/{at}");
            pointer == place || pointer.starts_with(&format!("{place}/"))
        })
        .map_or_else(String::new, |(_, index)| format!("/models/{index}"))
}

/// `POST /admin/endpoints/{id}` (S-16.27).
fn post(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let id = match id_of(&request)
            .and_then(|id| crate::settings::resources::endpoints::check_id(&id).map(|()| id))
        {
            Ok(id) => id,
            Err(error) => return error.structured().into_response(),
        };
        let (parts, body) = request.into_parts();
        let caller = By::of(&parts.extensions);
        let keys_allowed = caller.may_send_keys();
        let asked = match asked(&parts) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let sent = match read_json(&parts, body).await {
            Ok(bytes) => object_body(&bytes, "api_key, base_url and models"),
            Err(error) => Err(error),
        };
        let sent = match sent.and_then(|sent| connect_body(&sent)) {
            Ok(sent) => sent,
            Err(error) => return error.structured().into_response(),
        };
        let sheet = gate.sheets.in_use().ok();
        let found: Arc<OnceLock<Connected>> = Arc::new(OnceLock::new());
        let make = {
            let (found, id) = (Arc::clone(&found), id.clone());
            move |view: &View, staging: &Staging| {
                let mut doc = current(view.settings_file(), &staging.store)
                    .map_err(|why| read_error(&why))?;
                let disk = on_disk(view, staging)?;
                let (status, _) = keys::staged(view.settings_file(), &staging.store, &id, &var)
                    .map_err(|why| read_error(&why))?;
                let given = Given {
                    id: &id,
                    disk: &disk,
                    key: KeyNow::from(status),
                    sheet: sheet.as_deref().map(|in_use| &in_use.sheet),
                    keys_allowed,
                };
                let _ = found.set(connect(&mut doc, sent, &given)?);
                Ok(body_of(&doc))
            }
        };
        let after = {
            let id = id.clone();
            move |view: &View, staging: &Staging, _: Option<&str>| {
                let doc = current(view.settings_file(), &staging.store)?;
                let key = keys::staged(view.settings_file(), &staging.store, &id, &var)?;
                Ok::<_, String>(staged_view(&doc, &id, key))
            }
        };
        match staging_write(&gate, (asked, caller), make, after).await {
            Ok(Done {
                outcome: Outcome::Staged(staged, _),
                revision,
                after: Some(Ok(endpoint)),
            }) => {
                tracing::info!("staged the connection {id}");
                ok(&ConnectAnswer {
                    staged: texts(staged),
                    revision,
                    endpoint,
                })
            }
            Ok(Done {
                outcome: Outcome::Staged(..),
                after: Some(Err(reason)),
                ..
            }) => pending_error(&reason),
            Ok(Done {
                outcome: Outcome::DryRun(run),
                revision,
                ..
            }) => dry_answer(run, revision),
            Ok(Done { .. }) => server_error(
                "config_write_error",
                "an endpoint write staged without its answer",
                "the edit was staged; read the endpoints again",
            ),
            Err(failed) => failed
                .repointed_by(&|pointer| moved(pointer, found.get()))
                .into_response(),
        }
    })
}

/// A dry run's answer (E-1.4).
pub(crate) fn dry_answer(run: dry_run::DryRun, revision: String) -> Response {
    ok(&DryRunAnswer {
        dry_run: true,
        revision,
        changes: run.changes,
        restart_required: run.restart_required,
        imported: None,
    })
}

/// `DELETE /admin/endpoints/{id}` (S-16.28).
fn delete(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let id = match id_of(&request) {
            Ok(id) => id,
            Err(error) => return error.into_response(),
        };
        let (parts, _) = request.into_parts();
        let caller = By::of(&parts.extensions);
        let asked = match asked(&parts) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let found: Arc<OnceLock<Removed>> = Arc::new(OnceLock::new());
        let make = {
            let (found, id) = (Arc::clone(&found), id.clone());
            move |view: &View, staging: &Staging| {
                let mut doc = current(view.settings_file(), &staging.store)
                    .map_err(|why| read_error(&why))?;
                let _ = found.set(disconnect(&mut doc, &id)?);
                Ok(body_of(&doc))
            }
        };
        let after = |_: &View, _: &Staging, _: Option<&str>| ();
        match staging_write(&gate, (asked, caller), make, after).await {
            Ok(Done {
                outcome: Outcome::Staged(staged, _),
                revision,
                ..
            }) => {
                tracing::info!("staged the removal of the connection {id}");
                let removed = found.get().cloned().unwrap_or_default();
                ok(&DisconnectAnswer {
                    staged: texts(staged),
                    revision,
                    removed: RemovedView {
                        endpoint: removed.endpoint,
                        models: removed.models,
                        aliases: removed.aliases,
                    },
                })
            }
            Ok(Done {
                outcome: Outcome::DryRun(run),
                revision,
                ..
            }) => dry_answer(run, revision),
            Err(failed) => failed.repointed_by(&|_| String::new()).into_response(),
        }
    })
}

use crate::settings::resources::endpoints::PatchBody;
use crate::settings::resources::endpoints::PatchResult;
/// The routes' path.
const ENDPOINT_ONE_PATH: &str = "/admin/endpoints/{id}";

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ENDPOINT_ONE_GET: Route = Route {
    method: "GET",
    pattern: ENDPOINT_ONE_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: crate::settings::resources::endpoints::get_one,
    lists_problems: true,
    doc: Operation {
        id: "get_endpoint",
        description: "Reads one provider connection ([[endpoint]]) as it will be once the staged edit is applied: its protocol, address, the online models it serves, its headers with each value as \"***\", and its key only as status (set, missing or reenter) and hint, never the key itself. \
            pending says how it differs from what runs now (added, changed, removed or null), and running is the connection as in effect now (null when it does not run). \
            No such connection is 404 endpoint_not_found. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Online,
        marks: Marks::READ,
        path: ID_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The connection.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::endpoints::OneAnswer>,
                example: include_str!("../examples/get_endpoint.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ENDPOINT_ONE_PATCH: Route = Route {
    method: "PATCH",
    pattern: ENDPOINT_ONE_PATH,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: crate::settings::resources::endpoints::patch_one,
    lists_problems: true,
    doc: Operation {
        id: "update_endpoint",
        description: concat!(
            "Stages a change to some keys of one provider connection, on top of the staged edit when there is one, as a JSON merge patch: a key left out is unchanged, one set to null is removed, and headers merge (\"***\" keeps a header's value). \
             The id cannot change; a new base_url clears the saved key unless the same patch sends new api_key text, and addresses on this computer or the home network can only be written in gateway.toml by hand. \
             No such connection is 404 endpoint_not_found. ",
            staging_words!()
        ),
        tag: Tag::Online,
        marks: Marks {
            applies: Applies::Staged,
            restart: false,
            destructive: false,
        },
        path: ID_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<PatchBody>,
            example: include_str!("../examples/update_endpoint-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The connection as it will be once applied, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<PatchResult>,
                example: include_str!("../examples/update_endpoint.json"),
            },
        }],
    },
};

use crate::http::error::ErrorItem;
use crate::settings::resources::endpoints::pointer;
use crate::settings::resources::secrets::Name;
use crate::settings::resources::secrets::SecretRequest;
use crate::settings::resources::secrets::SecretResult;
use crate::settings::resources::secrets::SecretView;
use crate::settings::resources::secrets::Sent;
use crate::settings::resources::secrets::Sides;
use crate::settings::resources::secrets::listed;
use crate::settings::resources::secrets::name_of;
use crate::settings::resources::secrets::own_rejected;
use crate::settings::resources::secrets::put_in;
use crate::settings::resources::secrets::search_placed;
use crate::settings::resources::secrets::search_unplaced;
use crate::settings::resources::secrets::sent_of;
use crate::settings::resources::secrets::will_be;
use crate::settings::stage::Asked;
use crate::settings::stage::document as refusals;
use crate::settings::view::STARS;
use axum::http::StatusCode;
/// The words for one secret's path (E-2.2).
const SECRET_ONE_PATH: &[Parameter] = &[piece(
    "name",
    "The secret's name, as list_secrets gives it.",
    "endpoint.openai.api_key",
)];

/// How long the read may take, waiting for an edit included.
const SECRET_DISK_WAIT: Duration = Duration::from_secs(10);

/// One secret's path.
const SECRET_ONE: &str = "/admin/secrets/{name}";

/// What the writes stage: keys, used from the next request after the
/// apply.
const SECRET_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: false,
    destructive: false,
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SECRET_GET: Route = Route {
    method: "GET",
    pattern: "/admin/secrets",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_secrets,
    lists_problems: true,
    doc: Operation {
        id: "list_secrets",
        description: "Lists every secret setting with its state, never its value: server.api_key, endpoint.<id>.api_key for each connection, tools.web_search.api_key and hf.token. \
            Each shows status (set, missing or reenter) and hint as they will be once the staged edit is applied, variable (the environment variable a ${NAME} reference names, or null), used_by (the models or feature that use it), changeable, and pending (added, changed, removed or null). \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Every secret.",
            content: Content::Json {
                schema: schema::<crate::settings::resources::secrets::ListAnswer>,
                example: include_str!("../examples/list_secrets.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SECRET_PUT: Route = Route {
    method: "PUT",
    pattern: SECRET_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: put_secret,
    lists_problems: true,
    doc: Operation {
        id: "set_secret",
        description: concat!(
            "Stages a new key for one secret, on top of the staged edit when there is one: value is saved encrypted at the apply exactly as typed (a line break is refused; hf.token is trimmed of surrounding spaces and quotes), and \"***\" keeps the current key. \
             A variable is written as ${NAME} only where the settings already hold that same reference (a reference can only be added by editing gateway.toml). \
             server.api_key is refused with 422 config_write_rejected (so is tools.web_search.api_key while gateway.toml has no [tools.web_search] section), new hf.token text with 422 set_by_environment while HF_TOKEN decides it, and an unknown secret or connection is 404 secret_not_found. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: SECRET_WRITE_MARKS,
        path: SECRET_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<SecretRequest>,
            example: include_str!("../examples/set_secret-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The secret as it will be once applied, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<SecretResult>,
                example: include_str!("../examples/set_secret.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SECRET_DELETE: Route = Route {
    method: "DELETE",
    pattern: SECRET_ONE,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: delete_secret,
    lists_problems: true,
    doc: Operation {
        id: "remove_secret",
        description: concat!(
            "Stages the removal of one secret, the value written in gateway.toml and the key saved from the Settings page, on top of the staged edit when there is one; HF_TOKEN itself is never changed. \
             server.api_key is refused with 422 config_write_rejected, and an unknown secret or connection is 404 secret_not_found. ",
            staging_words!()
        ),
        tag: Tag::Settings,
        marks: SECRET_WRITE_MARKS,
        path: SECRET_ONE_PATH,
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The secret as it will be once applied, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<SecretResult>,
                example: include_str!("../examples/remove_secret.json"),
            },
        }],
    },
};

/// The revision and every secret, read now; why, when a file cannot be
/// read.
type SecretRead = Result<(String, Vec<SecretView>), String>;

/// Every secret read now, with the profile `running_profile` running:
/// the revision first, then the content.
fn read_secrets(view: &View, staging: &Staging, running_profile: Option<&str>) -> SecretRead {
    let revision = view.revision();
    let rows = review::rows_now(view, staging, running_profile)?;
    let (table, saved) = will_be(view.settings_file(), &staging.store)?;
    let live = staging.live.get();
    let var = |name: &str| std::env::var(name).ok();
    let sides = Sides {
        staged: (&table, &saved),
        running: (live.written.table(), &live.saved),
        own_key: live.api_key.as_str(),
        hf_decided: hf_decided(view),
        var: &var,
    };
    Ok((revision, listed(&sides, &rows)))
}

/// Whether `HF_TOKEN` decides the token, judged by `gateway.toml` on disk
/// (S-2.2, S-17.8).
fn hf_decided(view: &View) -> bool {
    let var = |name: &str| std::env::var(name).ok();
    config::read_text(view.settings_file())
        .is_ok_and(|(_, disk)| refusals::token_set_by(&disk, &var))
}

/// The secret named in the path.
///
/// # Errors
///
/// 400 for a name that is not valid text; 404 `secret_not_found`.
fn name_param(request: &Request) -> Result<Name, ApiError> {
    let raw = request
        .extensions()
        .get::<Params>()
        .and_then(|params| params.get("name"))
        .unwrap_or_default();
    let text = crate::auth::decode(&raw.replace('+', "%2B")).ok_or_else(|| {
        ApiError::malformed("the name in the path is not valid text").structured()
    })?;
    name_of(&text)
}

/// `GET /admin/secrets` (E-1.14).
fn get_secrets(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        let running_profile = gate.profiles.running().map(str::to_owned);
        let work = {
            let view = Arc::clone(&view);
            move || {
                view.notice_hand_edits();
                read_secrets(&view, &staging, running_profile.as_deref())
            }
        };
        match view.edits().run(SECRET_DISK_WAIT, work).await {
            Ok(Ok((revision, secrets))) => {
                let answer = ok(&crate::settings::resources::secrets::ListAnswer {
                    revision: revision.clone(),
                    secrets,
                });
                revision::with_etag(answer, &revision)
            }
            Ok(Err(reason)) => pending_error(&reason),
            Err(why) => late("reading the secrets", &why),
        }
    })
}

/// `PUT /admin/secrets/{name}` (E-1.14).
fn put_secret(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let name = match name_param(&request) {
            Ok(Name::Own) => return own_rejected().into_response(),
            Ok(name) => name,
            Err(error) => return error.into_response(),
        };
        let (parts, body) = request.into_parts();
        let asked = match asked(&parts) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let sent = match read_json(&parts, body).await {
            Ok(bytes) => sent_of(&bytes, &name),
            Err(error) => Err(error),
        };
        match sent {
            Ok(sent) => stage(&gate, &parts, asked, name, Some(sent)).await,
            Err(error) => error.structured().into_response(),
        }
    })
}

/// `DELETE /admin/secrets/{name}` (E-1.14).
fn delete_secret(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let name = match name_param(&request) {
            Ok(Name::Own) => return own_rejected().into_response(),
            Ok(name) => name,
            Err(error) => return error.into_response(),
        };
        let (parts, _) = request.into_parts();
        match asked(&parts) {
            Ok(asked) => stage(&gate, &parts, asked, name, None).await,
            Err(error) => error.structured().into_response(),
        }
    })
}

/// S-17.8's refusal of a `PUT` of the token while `HF_TOKEN` decides it,
/// pointing at `field`.
fn set_by_environment(field: &str) -> ApiError {
    let message = "The Hugging Face token is set by the environment variable HF_TOKEN.";
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorType::InvalidRequest,
        "set_by_environment",
        message,
    )
    .with_errors(vec![ErrorItem::new(
        field.to_owned(),
        message.to_owned(),
        None,
    )])
}

/// Why the settings cannot be read for a write (logged; never a value).
fn secrets_read_error(reason: &str) -> ApiError {
    tracing::error!("the settings cannot be read for a secret write: {reason}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        "config_read_error",
        "the settings file cannot be read; the Gateway's log says why",
    )
}

/// Stages `sent` as the secret `name`, or its removal for `None`, on the
/// settings as they are now, as every staging write does. New token text
/// is refused while `HF_TOKEN` decides the token (S-2.7, S-17.8; `"***"`
/// keeps the saved one, a reference goes to the reference check), and any
/// `PUT` of the web search's key while the settings have no
/// `[tools.web_search]`.
async fn stage(
    gate: &Arc<Gate>,
    parts: &Parts,
    asked: Asked,
    name: Name,
    sent: Option<Sent>,
) -> Response {
    let caller = By::of(&parts.extensions);
    let field = sent
        .as_ref()
        .map_or_else(String::new, |sent| pointer(&[sent.field()]));
    let place: Arc<OnceLock<String>> = Arc::new(OnceLock::new());
    let make = {
        let (place, name, field) = (Arc::clone(&place), name.clone(), field.clone());
        move |view: &View, staging: &Staging| {
            let new_text = matches!(&sent, Some(Sent::Value(text)) if text != STARS);
            if name == Name::HfToken && new_text && hf_decided(view) {
                return Err(set_by_environment(&field));
            }
            let mut doc = current(view.settings_file(), &staging.store)
                .map_err(|why| secrets_read_error(&why))?;
            if name == Name::WebSearch && sent.is_some() && !search_placed(&doc) {
                return Err(search_unplaced(&field));
            }
            let at = put_in(&mut doc, &name, sent.as_ref().map(Sent::written))?;
            let _ = place.set(at);
            Ok(body_of(&doc))
        }
    };
    let after = |view: &View, staging: &Staging, running: Option<&str>| {
        read_secrets(view, staging, running)
    };
    match staging_write(gate, (asked, caller), make, after).await {
        Ok(Done {
            outcome: Outcome::Staged(staged, _),
            revision,
            after: Some(Ok((_, list))),
        }) => match list.into_iter().find(|secret| secret.name == name.text()) {
            Some(secret) => {
                tracing::info!("staged a change to the secret {}", name.text());
                ok(&crate::settings::resources::secrets::StagedAnswer {
                    staged: texts(staged),
                    revision,
                    secret,
                })
            }
            None => server_error(
                "config_write_error",
                "a secret change staged without its answer",
                "the edit was staged; read the secrets again",
            ),
        },
        Ok(Done {
            outcome: Outcome::Staged(..),
            after: Some(Err(reason)),
            ..
        }) => pending_error(&reason),
        Ok(Done {
            outcome: Outcome::DryRun(run),
            revision,
            ..
        }) => ok(&DryRunAnswer {
            dry_run: true,
            revision,
            changes: run.changes,
            restart_required: run.restart_required,
            imported: None,
        }),
        Ok(Done { .. }) => server_error(
            "config_write_error",
            "a secret change staged without its answer",
            "the edit was staged; read the secrets again",
        ),
        Err(failed) => {
            let at = place.get().cloned();
            failed
                .repointed_by(&|pointer| {
                    if at.as_deref() == Some(pointer) {
                        field.clone()
                    } else {
                        String::new()
                    }
                })
                .into_response()
        }
    }
}

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod routes_tests;
