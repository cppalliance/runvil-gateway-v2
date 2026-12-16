//! A route's description for the OpenAPI document: its
//! operation's name, words, section tag, marks, query parameters, request
//! body and answers. Every [`Route`](super::Route) carries one, so a route
//! cannot be signed up without it.
//!
//! Body shapes come from the Rust types themselves ([`schema`]); examples
//! are JSON files in an `examples/` folder beside the area's `routes.rs`,
//! read in with `include_str!`.

use schemars::{JsonSchema, Schema, SchemaGenerator};

/// Gives a type's JSON shape, written into the generator's shared
/// definitions when it has a name.
pub(in crate::http) type SchemaFn = fn(&mut SchemaGenerator) -> Schema;

/// The JSON shape of `T`, for a [`SchemaFn`].
pub(crate) fn schema<T: JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    generator.subschema_for::<T>()
}

/// The shape of a secret given as text, such as the key: marked
/// `writeOnly`, since the Gateway never sends it back.
pub(crate) fn secret(_: &mut SchemaGenerator) -> Schema {
    schemars::json_schema!({"type": "string", "writeOnly": true})
}

/// Where the settings schema is.
const SETTINGS_SCHEMA: &str = "/admin/schema";

/// The shape of the settings file as JSON (`get_config`'s `config`): a
/// reference to the settings schema by its address.
pub(crate) fn settings_file(_: &mut SchemaGenerator) -> Schema {
    schemars::json_schema!({"$ref": SETTINGS_SCHEMA})
}

/// As [`settings_file`], or null.
pub(crate) fn settings_file_or_null(_: &mut SchemaGenerator) -> Schema {
    schemars::json_schema!({"anyOf": [{"$ref": SETTINGS_SCHEMA}, {"type": "null"}]})
}

/// The section an operation belongs to (E-2.2's `tags`): SPEC.md's
/// sections, COMPATIBILITY.md's for the contract's own status routes, and
/// ENHANCEMENTS.md's for the document itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tag {
    /// SPEC.md section 1.
    Running,
    /// SPEC.md section 2.
    Settings,
    /// SPEC.md section 3.
    Access,
    /// SPEC.md section 4.
    Serving,
    /// SPEC.md section 9.
    ModelList,
    /// SPEC.md section 10.
    Loading,
    /// SPEC.md section 12.
    Cards,
    /// SPEC.md section 13.
    Llama,
    /// SPEC.md section 16.
    Online,
    /// SPEC.md section 17.
    Finding,
    /// SPEC.md section 18.
    Downloads,
    /// SPEC.md section 19.
    OnComputer,
    /// SPEC.md section 20.
    Pages,
    /// SPEC.md section 21.
    Logs,
    /// SPEC.md section 23.
    Search,
    /// COMPATIBILITY.md section 7.
    Status,
    /// ENHANCEMENTS.md section 2.
    Docs,
}

impl Tag {
    /// The tag's name in the document: its section's title.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Running => "Starting, running and stopping",
            Self::Settings => "Settings",
            Self::Access => "Access and security",
            Self::Serving => "Serving routes for local models",
            Self::ModelList => "The model list and asking about a model",
            Self::Loading => "Loading and unloading models",
            Self::Cards => "Graphics cards, memory and fitting",
            Self::Llama => "llama.cpp: install, update, builds, fallback",
            Self::Online => "Online providers",
            Self::Finding => "Finding models",
            Self::Downloads => "Downloads",
            Self::OnComputer => "Models already on the computer",
            Self::Pages => "The web pages",
            Self::Logs => "Logs, monitoring and statistics",
            Self::Search => "Live transcription and web search",
            Self::Status => "Profiles, status and progress",
            Self::Docs => "Docs generated from the code",
        }
    }
}

/// When a change an operation makes takes effect (E-2.2's `x-applies`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applies {
    /// It changes nothing: a read.
    None,
    /// At once.
    AtOnce,
    /// At apply: a staged settings edit.
    Staged,
}

impl Applies {
    /// The mark's value in the document.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::AtOnce => "at_once",
            Self::Staged => "staged",
        }
    }
}

/// E-2.2's marks, other than `x-this-computer-only`, which comes from the
/// route's [`Access`](super::Access).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Marks {
    /// `x-applies`.
    pub(crate) applies: Applies,
    /// `x-restart`: a change it makes can need a restart.
    pub(crate) restart: bool,
    /// `x-destructive`: it deletes files or data, cancels work or stops
    /// the Gateway.
    pub(crate) destructive: bool,
}

impl Marks {
    /// A read: changes nothing.
    pub(crate) const READ: Self = Self {
        applies: Applies::None,
        restart: false,
        destructive: false,
    };

    /// A change that takes effect at once and destroys nothing.
    pub(crate) const AT_ONCE: Self = Self {
        applies: Applies::AtOnce,
        restart: false,
        destructive: false,
    };

    /// A change that takes effect at once and deletes, cancels or stops.
    pub(crate) const DESTRUCTIVE: Self = Self {
        applies: Applies::AtOnce,
        restart: false,
        destructive: true,
    };
}

/// One query parameter or request header.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Parameter {
    /// Its name.
    pub(crate) name: &'static str,
    /// What it is, in a sentence or two.
    pub(crate) description: &'static str,
    /// Whether the route needs it.
    pub(crate) required: bool,
    /// Its shape.
    pub(crate) schema: SchemaFn,
    /// An example value, as written in the query.
    pub(crate) example: &'static str,
}

/// The shape of a piece of a route's path: text.
fn text(_: &mut SchemaGenerator) -> Schema {
    schemars::json_schema!({"type": "string"})
}

/// The words for the piece `name` of a route's path (`{name}` or
/// `{*name}`): what it is and an example, so a reader, and Try it's
/// box on the API page, knows what to put there.
pub(crate) const fn piece(
    name: &'static str,
    description: &'static str,
    example: &'static str,
) -> Parameter {
    Parameter {
        name,
        description,
        required: true,
        schema: text,
        example,
    }
}

/// A request body: always JSON.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RequestBody {
    /// Its shape.
    pub(crate) schema: SchemaFn,
    /// An example, as JSON text.
    pub(crate) example: &'static str,
}

/// What an answer's body is.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Content {
    /// JSON of `schema`, with an example as JSON text.
    Json {
        /// Its shape.
        schema: SchemaFn,
        /// An example, as JSON text.
        example: &'static str,
    },
    /// JSON of `schema` sent as the JSON media type `media`, such as the
    /// settings schema's `application/schema+json`, with an example
    /// as JSON text.
    JsonAs {
        /// The media type.
        media: &'static str,
        /// Its shape.
        schema: SchemaFn,
        /// An example, as JSON text.
        example: &'static str,
    },
    /// Text of the media type `media`, such as `text/event-stream`, with an
    /// example.
    Text {
        /// The media type.
        media: &'static str,
        /// An example.
        example: &'static str,
    },
    /// No body.
    Empty,
}

/// One answer an operation gives when it works. Refusals are the error
/// envelope, which the document gives every operation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Answer {
    /// The status code.
    pub(crate) status: u16,
    /// When it is given, in a sentence.
    pub(crate) description: &'static str,
    /// Its body.
    pub(crate) content: Content,
}

/// A route's description.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Operation {
    /// The `operationId`: snake_case, unique.
    pub(crate) id: &'static str,
    /// Three to five sentences: what it does, its side effects, and when
    /// not to use it.
    pub(crate) description: &'static str,
    /// Its section.
    pub(crate) tag: Tag,
    /// Its marks.
    pub(crate) marks: Marks,
    /// The words for each named piece of its path, made by [`piece`]
    /// (every piece has its words: the document's tests check it).
    pub(crate) path: &'static [Parameter],
    /// Its query parameters.
    pub(crate) query: &'static [Parameter],
    /// Its request headers beyond sign-in, such as a Hugging Face token;
    /// a secret one has the [`secret`] shape.
    pub(crate) headers: &'static [Parameter],
    /// Its request body, if it takes one.
    pub(crate) body: Option<RequestBody>,
    /// Its answers when it works, in status order.
    pub(crate) answers: &'static [Answer],
}

/// A description for routes made by tests, which are never in the
/// document.
#[cfg(test)]
pub(crate) const FOR_TESTS: Operation = Operation {
    id: "for_tests",
    description: "A route made by a test.",
    tag: Tag::Running,
    marks: Marks::READ,
    path: &[],
    query: &[],
    headers: &[],
    body: None,
    answers: &[],
};
