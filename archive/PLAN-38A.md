# Plan: feature 38a, docs and page types made from the code

For the owner's approval before any code (new library, code organization).
Sources: ENHANCEMENTS.md E-2.1, E-2.2, E-2.5; ROADMAP-ORDER.md "Splits";
PLAN-MVP2.md "The registry"; WHAT-TO-STEAL-CHECK.md item 5.

## What you get

- The Gateway answers `GET /openapi.json` (E-2.1): a description of every route it serves, made from the routes themselves, with a copy kept in the repo at `docs/openapi.json`.
- The page's TypeScript knows the exact field names of every answer it reads, made from that same description. If the Gateway renames a field, the page's type check fails before a push.

## The approach (recommended)

**1. Each route carries its own description.** In each area's `routes.rs`, a route's sign-up (`Route { method, pattern, access, handler }`) gains one more required field, `doc`. It holds:
- the operation's name (`list_downloads`, snake_case);
- a description of three to five sentences;
- its section tag;
- its marks: `x-applies`, `x-restart` and `x-destructive`. `x-this-computer-only` comes from the route's existing access setting, so it is never written twice;
- its query parameters;
- its request body type;
- each answer: the status, the body type and an example.

The field is required, so a route without a description does not compile. Example bodies are small JSON files in an `examples/` folder beside `routes.rs`, so the route files stay under 500 lines.

**2. Body shapes come from the Rust types.** Each Rust type a route sends gains `#[derive(JsonSchema)]` from the `schemars` library, next to the `#[derive(Serialize)]` it already has. `schemars` follows the same renames and omissions serde uses, so the description shows what is really sent.
- About 8 routes build their answers by hand today (`json!`). Each gets a small Rust type that sends exactly the same bytes; the existing outside tests guard this.
- Request bodies keep their hand-written readers, so the error messages the spec requires stay exactly the same. Each body gets a matching type used only for the description, plus a test that the reader accepts that type's documented example.

**3. The Gateway builds the document.** A new `docs` area walks the route registry and builds the OpenAPI 3.1 document. It includes:
- the error envelope (C-11.1);
- the three ways to sign in (bearer key, `x-api-key`, the sign-in cookie);
- `info.version`.

It has no address or port, so it comes out the same on every computer. `docs` signs up `GET /openapi.json` with the key or the sign-in cookie, as E-2.1 says.

**4. The page's types are made from the committed copy.** A small generator in `xtask` reads `docs/openapi.json` and writes:
- `web/src/types/api.ts`, with one TypeScript type per answer and request body;
- `web/src/types/routes.ts`, the list of route paths. Paths with variable parts use TypeScript patterns, such as `` `/admin/hf/model/${string}/${string}` ``.

The page keeps reading every answer carefully (S-20.6: a bad field shows "—" and never breaks anything), and keeps its own camelCase view types. Two things change:
- its field picker becomes typed. For example, `field<SystemReport>(system, "cpu")` fails the type check if `cpu` is not a real field;
- its calls (`get`, `post`, `del` in `core/api.ts`) accept only paths from `routes.ts`. This is E-2.5's "the page calls only documented routes", checked by `tsc`.

The generated files hold types only, which disappear when the page is built, so `web/dist` stays byte for byte the same. The existing freshness check confirms this.

**Regenerating: one command, `cargo xtask docs`.** It:
1. builds the Gateway;
2. runs a new helper program in `gateway-conformance`. The helper starts the Gateway in a temporary home, as the tests do, fetches `/openapi.json`, then stops the Gateway and removes the folder (checked to be gone);
3. writes `docs/openapi.json`;
4. regenerates `web/src/types/`.

**Checks that fail a push.** No new commands: they run inside the existing ones.
- In `cargo nextest` (conformance, from outside):
  - the served document must equal `docs/openapi.json`;
  - for every documented path, a method that path does not have must get 405 and never 404. This proves each documented route exists without starting downloads or stopping the Gateway.
- In the gateway crate: every registry route appears exactly once in the document, and every example parses.
- In `cargo test -p xtask`, which needs no Node:
  - every operation has a unique snake_case name, three to five sentences, an example request (when it takes a body) and answer, and its marks (E-2.2);
  - `web/src/types/` equals a fresh generation from the committed copy;
  - the generated folder imports nothing and is never edited by hand.
- In `tsc`: the page uses only real fields and documented paths.

The chain: Rust types → served document → committed copy → page types → page.

## The alternative (no new library)

Write each type's JSON shape by hand in a small trait of our own instead of `schemars`. This adds no library, but every shape is written twice (the type and its description), and the two can drift apart; tests catch only some of that. It is about one more session of work and about 400 more lines.

Considered and not proposed:
- `utoipa` (MIT) needs one file that lists every route, which breaks your rule that no file lists them.
- `ts-rs` (MIT) would be a second, separate source for the page's types, and it writes files during tests, which breaks the temporary-folder rule.
- npm's `openapi-typescript` (MIT) would add a package tree for a job about 300 lines of `xtask` can do.

## New libraries

| Library | Version | License | Why |
|---|---|---|---|
| schemars (direct, gateway only; features `derive`, `std`) | 1.2.3, exact | MIT | Describes the JSON shape of each Rust type (JSON Schema 2020-12, the dialect OpenAPI 3.1 uses), following serde's renames. 38b reuses it for the settings schema (E-2.3) |
| schemars_derive (indirect) | 1.2.3 | MIT | Its derive macro. Uses `syn` 3, `quote` and `proc-macro2`, all already in the tree |
| serde_derive_internals (indirect) | 0.30.0 | MIT OR Apache-2.0 | Reads serde's attributes for the macro |
| dyn-clone (indirect) | 1.0.20 | MIT OR Apache-2.0 | Small helper |
| ref-cast, ref-cast-impl (indirect) | 1.0.27 | MIT OR Apache-2.0 | Small helper |

`serde` and `serde_json` are already in the tree. The TypeScript generator is hand-made in `xtask`, with no library. It accepts only the parts of JSON Schema that `schemars` produces for our types, and stops with a clear error on anything else, so it never writes a wrong type silently. Versions and licenses were read from crates.io on 2026-11-21. `cargo deny check` confirms them when the library is added.

## Changes to the code organization (for your approval)

- `crates/gateway/src/http/registry.rs`: `Route` gains `doc`. A new file, `http/registry/operation.rs`, holds the description's parts: operation, answer, parameter, tag and marks.
- New area `crates/gateway/src/docs.rs` with `docs/openapi.rs` (builds the document), `docs/routes.rs` (`GET /openapi.json`) and `docs-tests.rs`. 38b adds the schema and the `/docs` page here.
- Every area's `routes.rs` gains a `doc` for each route. A new `examples/` folder sits beside each `routes.rs`.
- Rust types that are sent or received gain `JsonSchema`. The answers built by hand become small types that send the same bytes.
- New `docs/openapi.json` at the repo root (the path E-2.5 names).
- New generated folder `web/src/types/` (`api.ts`, `routes.ts`, marked "made by `cargo xtask docs`; do not edit"). Any page file may import it; it imports nothing.
- `web/src/core/api.ts` and `core/pill.ts`: typed paths and typed field picking. Services, parts and screens switch to the typed picker.
- `crates/xtask`: a new `docs` command and modules `openapi_check.rs` and `ts_gen.rs`, each with a `-tests.rs`. `web.rs` gains the rule for the `types` folder.
- `crates/gateway-conformance`: a new helper program `src/bin/openapi-snapshot.rs` and new tests in `tests/docs.rs`.
- `not-yet-built.txt`: E-2.1, E-2.2 and E-2.5 become "partly built" lines (what is missing: `/mcp`, `/docs` and `/llms.txt` entries; `x-scope`; the rest of E-2.5).

## Left for 38b (and 27)

- The settings schema, `GET /admin/schema` and `docs/config.schema.json` (E-2.3).
- The `/docs` page (E-2.4). Its About link waits for 35.
- The rest of E-2.5:
  - the schema's freshness;
  - "every changeable setting has a route";
  - the breaking-change check against the last release's copy (there is no release yet).
- `x-scope` goes with 27 (scoped keys).

## Size and risks

**Size:** 2 sessions, 3 if the hand-built answers take longer.
- Session 1: the registry field, `schemars`, the document, the route, the refresh command and the checks.
- Session 2: describing all 26 routes, the page's typed reading, then the review.

**Risks:**
- **Workshop compatibility.** Nothing a caller sees changes except the new `GET /openapi.json`, which the spec asks for and which needs the key. Turning hand-built answers into types must keep every byte, including key order and `null` versus a missing field. The existing conformance and golden tests stay unchanged and must pass. A before-and-after byte comparison is added for each converted route.
- **Description-only request types can drift from the hand-written readers.** Mitigated by the example test. Keeping the readers keeps the spec's exact error messages.
- **Passed-through answers are described only loosely**: Hugging Face search and model pages (S-17.13), and chat completions, which are OpenAI's shape. The page's Discover screen gets little help from types there and keeps reading carefully.
- **Fields with fixed text values** (such as `state`) are described as plain text in 38a. Listing their allowed values would be a later, separate change.
- **Upgrading `schemars` can change the document's wording.** It is pinned exactly, and any change shows as a difference in the committed copy.
- **If the generated types disagree with what the page reads today,** that is a real mismatch. The page is fixed in the same change, never the Gateway's answer.
- **Every later feature** must give each new route its description and examples and run `cargo xtask docs`. The checks enforce this.

## Your answers needed before code

1. `schemars` (MIT) with a hand-made TypeScript generator, or the no-library alternative.
2. The code organization above.
3. A yes to building 38a before the admin API (ENHANCEMENTS.md orders 37, 38, 39).
