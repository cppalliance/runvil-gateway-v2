# Plan for feature 38b: the settings schema, Settings > API and `/docs`

Sprint 16, milestones 16.39 to 16.43 (draft by the plan helper, 2026-11-26;
not yet accepted). Spec read at gateway-spec `0441649`. The screen follows the
approved sketch `sketches/settings-api.html` (decision 512 item 3). The plan
ends with a build in which you open Settings > API and see every route and
every setting described (see "How you try it").

## In short (for the owner)

Feature 38a made the Gateway describe its own routes (`GET /openapi.json`)
and keep a copy in the repo. Feature 38b finishes the job:

- **The settings schema** (E-2.3): the Gateway also describes every setting
  in `gateway.toml`: what it means, its default, its allowed values, when a
  change takes effect, and whether it is a secret, edited by hand only, or
  kept with no effect. It is made from the same lists the Gateway checks the
  settings with, so it cannot drift. A copy is kept in the repo
  (`docs/config.schema.json`) and the tests fail if it goes stale.
- **Settings > API** on the page, as in your approved sketch: two tabs,
  **Routes** (every route grouped, with a filter box; click a route to see
  what it does, its marks, its parameters and example answers) and
  **Settings reference** (every setting in a table).
- **`/docs`**: the same view on a page of its own. "Open in a new tab" on
  Settings > API opens it. It stands in for the spec's "API reference" link
  in About (decision 512).
- **Inside Workshop's panel**, the API section shows one line: "The API
  reference opens in a browser: open Settings from the tray."

Nothing here changes what Workshop or any program gets from the Gateway's
existing routes. Two new routes are added: `GET /admin/schema` and
`GET /docs`. No new library is needed (`schemars` from 38a is reused).

No question needs you before the build. Five milestones, one helper each.

## Already built (no work)

- **The route description (38a):** `GET /openapi.json` (E-2.1) made from
  the route registry, 94 operations with names, three-to-five-sentence
  descriptions, examples, tags and the marks `x-applies` (all three values
  now in use), `x-restart`, `x-destructive`, `x-this-computer-only`; the
  three ways to sign in; secret fields marked `writeOnly`; the error
  envelope. Code in `crates/gateway/src/docs/` (`openapi.rs`, `routes.rs`)
  and `http/registry/operation.rs`.
- **The committed copy and its checks (38a):** `docs/openapi.json`; `cargo
  xtask docs` refreshes it and the page's generated types
  (`web/src/types/`); the conformance helper `openapi-snapshot`; tests that
  the served copy equals the committed one, every route is documented
  once, each operation has its description, example and marks (E-2.2), and
  the page calls only documented paths (`tsc`, E-2.5's S-20.5 point).
- **What the schema is made from:** `settings/keys.rs` (166 keys, each with
  its rule: text, true/false, whole number with range, number with range,
  one of a list, list of text, table, or a custom check; and which keys are
  kept with no effect, S-2.32) and `settings/view/entries.rs` (each of the
  63 section settings' default, "takes effect" words read as `applies`,
  hand-edit-only S-2.11, secret S-2.12).
- **The page's frame for it:** the Settings screen with sections that sign
  themselves up (`web/src/screens/settings/`, `core/registry.ts`), System
  (order 10) and Engines (order 30); browser and panel modes
  (`core/mode.ts`); the not-signed-in message of S-20.3 (`core/api.ts`);
  the page's files served with S-3.13's headers (`crates/gateway/src/web.rs`,
  `web/routes.rs`).

Not there yet: any description text for the settings (the key lists hold
rules, not words); `GET /admin/schema`; `GET /docs`; anything on the page.

## Screens and the approved sketch

Everything on screen is in the approved sketch `sketches/settings-api.html`
(decision 512 item 3), so no new sketch is needed:
- "API" last in Settings' side list;
- the heading "Runvil Gateway API", a version pill, an "OpenAPI 3.1" pill,
  "Open in a new tab ↗", the short note under it;
- the pill tabs "Routes 94" and "Settings reference", the filter box, "n of
  N" while filtering, "No route matches …" / "No setting matches …";
- groups (closed except the first; all open while filtering), each route
  row (method badge, path, name, marks), an opened route (description,
  "Name for programs", "Sign in", marks, parameters table, example request
  body, the answers as status tabs with "refusal or failure" for the error
  answer, "No body.");
- the settings table (key and kind, meaning, "Default · Allowed", "Takes
  effect: …", the marks "Edit gateway.toml by hand", "Secret: never shown",
  "Kept, no effect");
- inside Workshop's panel: the one line.

Left out, as decision 512 says: the two download links (already in
LATER.md). Also not drawn, so not built: "Try it", "Copy as a command",
field-by-field body tables, links from a setting to its routes (the
sketch's "could come later" list).

## Scope by spec ID

- **E-2.3** in full: `GET /admin/schema`, JSON Schema 2020-12, in the JSON
  shape `GET /admin/config` shows and `PUT /admin/config` takes; every
  section and key with type, description, default, allowed values or
  range, `x-applies`, `x-changeable: false` (S-2.11), `writeOnly: true`
  (S-2.12), `x-no-effect: true` (S-2.5, S-2.32); 200 with
  `Content-Type: application/schema+json`; key or sign-in cookie; the
  OpenAPI document refers to it for every configuration body.
- **E-2.4** in full: `GET /docs` (the page, S-3.13's headers, nothing from
  another site, this computer only, 403 from another computer, the
  not-signed-in message without the cookie) and the view itself (routes
  grouped by tag with descriptions, examples, marks and a filter box; the
  settings reference). The About link: Settings > API stands in for it
  (decision 512); About itself (S-20.27) stays with feature 35.
- **E-2.5**, the rest that can be built now: `docs/config.schema.json` and
  its freshness (one command refreshes both copies); "every changeable
  setting can be written through some operation in the document".
- **E-2.1**, the `/docs` entry (`/mcp` and `/llms.txt` come with 39).
- **C-8.4** (as a rule the page follows, not a new contract test): the
  panel reaches only `/admin/` paths, so the panel shows the one line and
  never calls `/openapi.json` or `/docs`.
- **Required in every feature (R-7, D-108):** cross-site blocking on both
  new routes (S-3.18, tested); no settings file is written by this feature
  (S-2.33 not touched); no new call to another server, and both routes
  answer from memory at once (S-8.5's request limit applies as for every
  route; nothing waits).
- **Docs:** both new routes' descriptions and examples in
  `docs/openapi.json`; `cargo xtask docs`; the page's generated types.

**Not in 38b:** `x-scope` (E-2.2, with scoped keys, feature 27); the
breaking-change check against the last release's copy (E-2.5: there is no
release yet, so it stays "partly built"); `/mcp` and `/llms.txt` (39); the
About section's version and license (S-20.27, feature 35).

## The milestones, in build order

Each is built test-first, tests named by spec ID (for example
`e2_3_every_key_has_a_description`), with inside tests and, where visible
from outside, conformance tests that start the built Gateway. Page code gets
Node unit tests first; browser specs are written by the helper and run by the
conductor (one Chrome, alarm on). No new top-level code area: the schema
builder goes in the existing `docs` area, its words beside the keys in
`settings`, the page parts under `web/src/parts/` and `web/src/services/`.

### 16.39, feature 38b (a): the settings schema, the sections
Behind the scenes; no page change.
- Each key in the key lists gets a required short description in the
  spec's words (decision 513), first for the sections: `[server]`,
  `[timeouts]`, `[local]`, `[downloads]`, `[hf]`, `[tools.web_search]`,
  `[stt]`, `[ui]`, `[workshop]`. `settings/keys.rs` is split into
  `settings/keys/` files by group to stay under 500 lines (a split inside
  the area).
- A schema builder in `docs/config_schema.rs` walks the key lists and
  `view/entries.rs`: type, range or choices, description, `default`
  (decision 514), `x-applies` (S-2.6's five values), `x-changeable: false`,
  `writeOnly: true`, `x-no-effect: true`; the top-level `config-version`;
  keys in a fixed order so the output is the same on every computer.
- `GET /admin/schema` (key or cookie, `application/schema+json`), with its
  description and example in the route registry.
- `docs/config.schema.json` committed; `cargo xtask docs` writes both
  copies; conformance test: served equals committed; the `/openapi.json`
  bodies of `get_config`, `stage_config` and the review's `config` refer
  to the schema (decision 516).
- Tests: `e2_3_schema_served_as_schema_json_with_key_or_cookie`,
  `e2_3_section_keys_have_type_default_range_and_marks`,
  `e2_3_hand_edit_secret_and_no_effect_marks_match_the_key_lists`,
  `e2_3_every_setting_of_get_config_is_in_the_schema_and_back`,
  `e2_5_committed_schema_equals_the_served_one`, the cross-site refusal
  (`s3_18_…`), 401 without a key.

### 16.40, feature 38b (b): the schema, the entries and custom shapes
Behind the scenes.
- Descriptions for the entries' keys: `[[local_model]]` (with its
  `speculative` and `multimodal_projector` tables), `[[model]]` (with
  `capabilities`), `[[endpoint]]`, `[[alias]]`, `[[stt_model]]`,
  `[[profile]]`, `[[dominion]]`; arrays of tables as arrays of objects,
  with their required keys.
- Each custom check gets its schema shape beside it (decision 515): for
  example `scan_dirs` as a list of folders or `{path, subfolders}`, the
  origins list, headers, the web search counts.
- `x-applies` for the entries' keys (decision 517).
- Checks: every key has a description (`e2_3_every_key_has_a_description`);
  every rule kind has a schema shape (the build stops on one without);
  E-2.5's `e2_5_every_changeable_setting_can_be_written_by_an_operation`
  (each key not marked `x-changeable: false` is reachable through a
  documented body that refers to the schema); the page's generated types
  still build (`npm run typecheck`).
- not-yet-built.txt: E-2.3 goes; E-2.5's line keeps only the
  breaking-change check; E-2.2's line keeps only `x-scope` (its "no route
  yet" words are stale since 26).

### 16.41, feature 38b (c): Settings > API, the Routes tab
- A reader in `web/src/services/` that turns `/openapi.json` into the
  view's rows, field by field (a bad field shows "—", never breaks the
  list, S-20.6's rule): groups in the document's tag order, each route's
  method, path, name, description, sign-in words (decision 518), marks in
  plain words with the code name on hover, parameters, request example,
  answers by status. The filter: every typed word must appear in the
  method, path, name, group or description (the sketch's rule).
- The section `web/src/parts/api/` (key `api`, label "API", order 90,
  address `#/settings/api`), in both modes: in a browser the heading,
  pills, note, tabs (the Settings reference tab is a placeholder until
  16.42), filter, groups and opened route as in the sketch; in Workshop's
  panel only the one line, and no call at all (decision 519).
- Node tests first: `e2_4_routes_grouped_by_tag_in_document_order`,
  `e2_4_filter_needs_every_word`, `e2_4_marks_in_plain_words`,
  `e2_4_a_bad_field_shows_a_dash`, `e2_4_panel_shows_only_the_line`.
- Browser spec for the conductor: `web/tests/api-docs.spec.ts` (browser:
  the list, filter "download", open a route, switch answers, nothing
  matches; panel: the one line and no call to `/openapi.json`).

### 16.42, feature 38b (d): the Settings reference tab
- A reader that turns `/admin/schema` into tables: one group per section
  (`[server]`, `[tools.web_search]`, `[[local_model]]`, …), one row per key
  with its kind in plain words (text, true / false, whole number, number,
  choice, list of text, table), meaning, default (decision 514), allowed
  values, "Takes effect: …", and the three marks. The filter narrows by
  section, key or words.
- Node tests first: `e2_4_settings_reference_rows_from_the_schema`,
  `e2_4_settings_reference_marks`, `e2_4_settings_filter`.
- Browser spec: `web/tests/api-docs.spec.ts` gains the Settings reference
  tab (rows, marks, filter, nothing matches).

### 16.43, feature 38b (e): `/docs`, "Open in a new tab", the build to try
- `GET /docs`: the page on its own, in a new file `web/src/docs.html` with
  its own small script entry `docs.ts` that shows only the API view (no
  rail, no hardware pills, no polling); served with S-3.13's headers, this
  computer only, like `/config/` (decision 520). Without the cookie its
  calls get 401 and it shows the not-signed-in words (decision 521). Its
  route description goes in the document (E-2.1's `/docs` entry).
- "Open in a new tab ↗" on Settings > API opens `/docs` in a new tab (not
  shown on `/docs` itself).
- Tests: inside `e2_4_docs_is_this_computer_only` (403 from another
  computer, inside only, as S-20.1's), outside
  `e2_4_docs_page_has_the_settings_page_headers`,
  `e2_4_docs_page_loads_nothing_from_another_site` (every script, style and
  image address in it is the Gateway's own), `e2_1_docs_is_documented`;
  `cargo xtask web-check` covers the new files.
- Browser spec for the conductor: `web/tests/docs-page.spec.ts` (`/docs`
  shows the routes and settings; without the cookie, the not-signed-in
  words; "Open in a new tab" opens it).
- not-yet-built.txt: E-2.4 goes; E-2.1's line keeps `/mcp` and `/llms.txt`.
- The release build for you to try.

## Decisions proposed (numbered after decision 512)

513. **The settings' words live beside their keys:** each key in the key
     lists gets a required description, so a key without words does not
     compile; the lists are split into `settings/keys/` files by group (a
     split inside the area). Words come from the spec's sentences for each
     key, kept to one or two plain sentences.
514. **Defaults:** a fixed default goes in the schema's `default`; a default
     the Gateway works out (the state folder, the models folder under
     `cache_dir`, the Hugging Face cache, the key the Gateway makes) is
     said in words at the end of the description instead, so the schema
     never shows a made-up value. The reference shows "Default:" only when
     there is one; a secret's is "none".
515. **Custom checks carry their own schema shape** next to the check, and
     the builder stops with a clear error on a rule without one.
516. **The OpenAPI document refers to the schema by address**
     (`"$ref": "/admin/schema"` on each configuration body), and the
     page's type generator reads that reference as a loose object, as it
     reads `config` today. Easy to change to an embedded copy later.
517. **`x-applies` for the entries' keys** (`[[local_model]]` and the rest,
     which S-2.6 does not list): each entry's keys take the value the spec
     gives that entry (for example next load for a local model's load
     settings, apply for a connection); where the spec gives none, the
     helper lists them in its report for the owner instead of guessing.
518. **"Sign in" words on a route:** "The Gateway's key (`Authorization:
     Bearer` or `x-api-key`), or the Settings page's sign-in" for most;
     "No key needed" (and the green mark) for open routes such as
     `/health`; "No key needed from a program on this computer; otherwise
     the key or sign-in" for the keyless routes of S-3.2.
519. **In Workshop's panel the section makes no call** (not even to
     `/admin/schema`, which the panel could reach): it shows only the line.
520. **`/docs` is its own small page** (`docs.html`, script `docs.js`,
     both inside the page's build) rather than a redirect to `/config/`, so
     it opens alone, as the sketch shows. It is admitted like `/config/`
     (this computer only; the HTML needs no key, the data needs the
     cookie).
521. **Without the cookie, `/docs` shows S-20.3's sentence** ("This page
     isn't signed in to the Gateway. Open Settings from the Gateway's tray
     icon. …"), which says what E-2.4 asks ("open Settings from the tray
     first").
522. **The API section's address is `#/settings/api`**, order 90 (last),
     as decision 479 and the sketch place it (SPEC-QUESTIONS.md row 46
     asks the spec side to add it to S-20.7's list).

## Questions for the owner

None. The spec and the approved sketch (decision 512 item 3) settle
everything; the choices above are small and easy to change.

## Things to watch (nothing to build; the spec settles them)

- **Size of 16.39 and 16.40:** about 166 keys need words. If a helper runs
  out of room, the conductor splits the rest into one more milestone; the
  "every key has a description" check only switches on in 16.40.
- **The page's type generator** accepts only the JSON Schema parts it
  knows; the new reference and the new route's answer must not make it
  fail or write a wrong type. Any change there is in `crates/xtask`.
- **The panel could reach `/admin/schema`** (it is under `/admin/`), but
  decision 512 keeps the panel to the one line; no change to Workshop.
- **The document grows** (two routes, and the schema copy is about as big
  again). The page reads both once when the section opens.
- **E-2.5's breaking-change check** waits for a first release; its line in
  not-yet-built.txt stays.
- **Settings > About** (S-20.27: version and license) is still feature 35;
  the API link it would have held is here instead (decision 512).

## Later list (proposed for LATER.md)

Already there: the two download links. Also from the sketch's own "could
come later": "Try it"; "Copy as a command"; field-by-field body tables;
links from a setting to the routes that change it.

## How you try it (after 16.43)

1. Quit the Gateway from its tray icon, swap in the new build the way you
   did before, then start Workshop (or the Gateway) again.
2. Right-click the Gateway's tray icon and choose Settings. In the menu on
   the left choose **Settings**, then **API**, the last item in the list.
3. You see "Runvil Gateway API" with the version. Under **Routes** the
   first group is open. Type the word download in the filter box: only the
   download routes stay, and a count shows how many. Click one of them: you
   see what it does, its marks (for example "Waits for Apply") and example
   answers. Click the status buttons to switch between the answers.
4. Click **Settings reference**: every setting in gateway.toml, with what
   it means, its default, the values it allows and when a change takes
   effect. Your keys are never shown here, only the word "Secret".
5. Click **Open in a new tab ↗** at the top right: a new browser tab opens
   with the same view on a page of its own, with nothing else around it.
   Its address ends in /docs. Try the filter and both tabs there too.
6. Close the browser completely, open it again and go to that same /docs
   address (from the browser's history): the page now says it isn't signed
   in and tells you to open Settings from the tray. Do that, then the /docs
   address works again in that browser.
7. In Workshop, open the Gateway's settings panel, then Settings > API: it
   shows one line telling you to open Settings from the tray, and no "Open
   in a new tab" button.

Nothing you do here changes a setting: the view only reads.

## Done: 38b part (milestone 16.39)

Feature 38b part a, the settings schema for the sections.

**What the Gateway now does.** `GET /admin/schema` (key or sign-in cookie,
any peer the listener admits, as E-2.3 says; cross-site requests refused,
S-3.18) answers `gateway.toml` described in JSON Schema 2020-12, sent as
`application/schema+json`, in the JSON shape `get_config` shows as `config`.
It is made from the same key lists the Gateway checks the settings with:
every section key of `[server]`, `[timeouts]`, `[local]`, `[downloads]`,
`[hf]`, `[tools.web_search]`, `[stt]`, `[ui]` and `[workshop]` has its type,
range or choices, its words, its fixed default, `x-applies`,
`x-changeable: false` (S-2.11), `writeOnly: true` (secrets) and
`x-no-effect: true` (S-2.32's kept keys); `config-version` is `const 0`.
The entry lists (`[[local_model]]` and the rest) are lists of tables for
now. The committed copy `docs/config.schema.json` is refreshed by
`cargo xtask docs` with `docs/openapi.json`; the configuration bodies of
`get_config`, `stage_config` and the review refer to it by address
(`"$ref": "/admin/schema"`, decision 516). Nothing else any caller gets
changed.

**Files.** Split inside the settings area (no approval needed):
`settings/keys.rs` is now `keys.rs` plus `keys/sections.rs` (with the
words) and `keys/entries.rs` (unchanged keys). `settings/schema.rs` (a
key's words; a custom check carries its JSON shape, decision 515),
`settings/values.rs` (the sections' check shapes), `docs/config_schema.rs`
(the builder), `docs/routes.rs` (the route), `http/registry/operation.rs`
(`Content::JsonAs`, the schema reference), `docs/openapi.rs`, the three
configuration body types, `xtask` (`ts_gen.rs` reads the reference as a
loose object and reads `application/schema+json`; `openapi_check.rs`
writes both copies), `openapi-snapshot` (fetches both), the route table
(`http-routes-tests.rs`), READMEs,
`not-yet-built.txt` (E-2.3 now "partly built"; E-2.5 loses the schema copy
item).

**Tests.** Inside: `e2_3_the_schema_is_json_schema_2020_12_in_the_spec_s_order`,
`e2_3_section_keys_have_type_default_range_and_marks`,
`e2_3_hand_edit_secret_and_no_effect_marks_match_the_key_lists`,
`e2_3_entry_lists_are_lists_of_tables_for_now`,
`e2_3_configuration_bodies_refer_to_the_schema`,
`e2_3_every_top_level_name_has_a_shape_and_words`. Outside (built
Gateway): `e2_3_schema_served_as_schema_json_with_key_or_cookie` (401
without), `s3_18_e2_3_the_schema_refuses_another_website`,
`e2_5_committed_schema_equals_the_served_one`,
`e2_3_every_setting_of_get_config_is_in_the_schema_and_back`.

**Left for 16.40.** Words, shapes, required keys and `x-applies` for the
entry lists' keys; shapes for the entries' custom checks; the "every key
has a description" and "every changeable setting can be written" checks.
`server.mcp_server` has words only (no default or `x-applies` in the
schema) until its entry comes with feature 39.

**Known, temporary difference (16.39 review; 16.45):** the schema's `x-applies` follows what this build does, so five keys the spec says apply live (`server.lan_access`, `server.lan_port`, `local.embedding_model`, `hf.cache_dir`; `local.model_storage_dir` at the next download) say `next_start` until their features make them live. `local.scan_dirs` went live in 16.45 and now says `apply`. The committed schema changes as each one goes live.

## Done: 38b part (milestone 16.40)

Feature 38b part b, the settings schema for the entry lists.

**What the Gateway now does.** `GET /admin/schema` (and the committed
`docs/config.schema.json`) now describes every key of every entry list:
`[[local_model]]` (with its `speculative` and `multimodal_projector`
tables), `[[model]]` (with `capabilities`), `[[endpoint]]`, `[[alias]]`,
`[[stt_model]]`, `[[profile]]` and `[[dominion]]`. Each list is an array of
objects with its keys, the keys each entry must have, and no others. Each
key has its type, range or choices, words from the spec, the fixed default
where the spec gives one (for example `gpu_layers` "auto", `engine`
"llama-cpp", `endpoint.enabled` true; "the model server's own" is said in
words, decision 514), `x-applies` (decision 517, from the same rule the
review uses: load settings at the next load, the other local model keys,
connections, online models, aliases and profiles at apply, `env` and
speech models at the next start), `x-changeable: false` for a model's
`env` (S-11.24), `writeOnly` for a connection's key, and `x-no-effect` for
S-2.32's kept keys. Every custom check carries its JSON shape (12 new:
headers, provider, gpu_layers, memory_mapping, chat_template, the two
thinking-budget checks, gpus, tensor_split, adapters, a speech source and
sha256). A key without words, or a check without a shape, now stops the
build. Nothing any caller gets from the other routes changed; the OpenAPI
document and the page's types are unchanged.

**Files.** Split inside the settings area (no approval needed):
`settings/keys/entries.rs` is now `entries.rs` plus `keys/local_model.rs`.
`settings/keys.rs` (the build check, `kept`), `settings/schema.rs` (a check
needs its shape; an entry key's default, secret and hand-edit marks),
`settings/values.rs` (the shapes), `settings/stage/review/rows.rs`
(`entry_key_applies`, the same rule as before, without the running
profile), `docs/config_schema.rs` (entries), `docs/config.schema.json`,
`crates/gateway/README.md`, `not-yet-built.txt`.

**Tests.** Inside: `e2_3_every_key_has_a_description`,
`e2_3_entry_lists_are_arrays_of_described_objects` (replaces the "for now"
test), `e2_5_every_changeable_setting_can_be_written_by_an_operation`, and,
pinned to the spec's own words rather than the code's lists (16.39
review): `e2_3_s2_11_only_the_spec_s_hand_edit_settings_are_not_changeable`,
`e2_3_s2_12_only_the_spec_s_secrets_are_write_only`,
`e2_3_s2_32_the_keys_kept_with_no_effect`,
`e2_3_defaults_from_the_spec_s_tables`,
`e2_3_ranges_and_choices_from_the_spec`,
`e2_3_required_keys_and_x_applies_of_the_entries_from_the_spec`. Outside:
`e2_3_served_schema_describes_every_entry_key`.

**Left.** not-yet-built.txt: E-2.3 keeps only `server.mcp_server`'s default
and `x-applies` (its entry comes with feature 39); E-2.5 keeps only the
breaking-change check; E-2.2 keeps only `x-scope`.

**After the 16.40 review:** the schema never refuses a value the Gateway
takes. `memory_mapping` is plain text in the schema, its six values named
in its words (the Gateway also takes other letter case and spaces around
them, S-11.2); an adapter's path has no longest length in the schema, its
words say 1 to 512 characters with spaces around not counted (S-15.1). No
other key is trimmed or case-folded before its check. Test:
`e2_3_s11_2_s15_1_values_the_gateway_accepts_pass_the_schema`.

## Done: 38b part (milestone 16.41)

Feature 38b part c, Settings > API with the Routes tab.

**What the Gateway now does.** The Settings page has an **API** item, last
in its list (`#/settings/api`, order 90, decision 522). Opened in a browser,
it looks like the approved sketch. You see "Runvil Gateway API", a version
pill (the description's `info.version`), an "OpenAPI 3.1" pill, the note,
and the pill tabs "Routes 95" and "Settings reference". Every route in the
Gateway's own `/openapi.json` is listed, grouped by tag in the document's
order. Only the first group is open, and a click opens or closes the
others. Each row shows its method badge, path, name and marks; the marks
are in plain words, with the code name on hover, and open routes get the
green "No key needed". The filter box keeps a route only when every typed
word appears in its method, path, name, group or description. While you
type, every group left is open, "n of N" shows how many routes match, and
"No route matches "…"." shows when none do. Clicking a route opens it:
what it does, "Name for programs", "Sign in" (decision 518), its marks, a
parameters table, the example request body, and the answers as status
buttons ("refusal or failure" for the error answer, "No body." where there
is none). A field the page can't read shows "—" and never breaks the list.
The description is read once, with the sign-in cookie and never a key,
through a new browser-only call in `core/api.ts` (`inBrowserOnly`, typed to
`/openapi.json`). Inside Workshop's panel the section shows only "The API
reference opens in a browser: open Settings from the tray." and asks for
nothing (decision 519, C-8.4).

**Files.** New: `web/src/services/api-docs.ts` (the reader and the filter),
`web/src/parts/api/` (`register.ts`, `controller.ts`, `draw.ts`,
`api.css`), `web/tests/api-docs.spec.ts`. Changed: `web/src/core/api.ts`
(`inBrowserOnly`); `web/tests/caches.spec.ts` and
`web/tests/llama-cpp.spec.ts` (Settings' list is now System, Engines,
API); `web/dist`; `not-yet-built.txt` (E-2.4 is "partly built": the ID
check needs that once E-2.4 has tests).

**Tests.** Node: `e2_4_routes_grouped_by_tag_in_document_order`,
`e2_4_filter_needs_every_word`, `e2_4_marks_in_plain_words`,
`e2_4_a_bad_field_shows_a_dash`, `e2_4_panel_shows_only_the_line`,
`e2_4_the_description_is_read_once_with_the_first_group_open`,
`e2_4_filtering_opens_every_group_counts_and_says_when_nothing_matches`,
`e2_4_a_route_opens_with_its_first_answer_and_the_answers_switch`,
`e2_4_a_closed_section_shows_nothing_more`,
`e2_4_the_description_is_read_only_in_a_browser`. Browser
(`api-docs.spec.ts`, for the conductor to run): the list in a browser, the
filter and nothing matching, an opened route and its answers, and the
panel's one line with no call.

**Left.** 16.42: the Settings reference tab (a placeholder line until
then). 16.43: `/docs` and "Open in a new tab ↗" (not shown yet, since
`/docs` doesn't exist).

## Done: 38b part (milestone 16.42)

Feature 38b part d, the Settings reference tab of Settings > API.

**What the Gateway now does.** In a browser, the **Settings reference** tab
lists every setting of `gateway.toml`, read from the Gateway's own
`GET /admin/schema` (with the sign-in cookie, never a key). The schema is
read once, at the same time as the description, when the section opens.
It looks like the approved sketch: a card per section headed as in the
file (`[server]`, `[[local_model]]`), with "n settings". A table inside a
section or an entry is a card of its own after it (`[tools.web_search]`,
`[local_model.speculative]`, `[model.capabilities]`), and `config-version`
is under "Top of the file". Each row shows:
- the key, with its kind in plain words (text, true / false, whole number,
  number, choice, list of …, table);
- its meaning, with "Required · Default: … · Allowed: …" under it ("Default"
  only when the schema gives one, a secret's "none", decision 514);
- "Takes effect: Next start / Next request / Apply / Next download / Next
  load" (none for a key kept with no effect);
- the marks "Edit gateway.toml by hand", "Secret: never shown" and "Kept, no
  effect", each with its code name on hover.

The filter keeps a row when every typed word appears in its section, key or
meaning. "No setting matches "…"." shows when none does, and there is no
count on this tab, as the sketch draws it. A field the page can't read shows
"—". If the schema can't be read, the reason shows as a notice, the tab
stays empty and the Routes tab still works. Inside Workshop's panel nothing
changed: the one line, and no call. Everything is set as text.

The owner accepted three choices: no count and no open/close on this tab;
"Top of the file", with nested tables as cards of their own (their own
one-line words are not shown; their keys' words are); "Required" in the line
under the meaning.

**Files.** New: `web/src/services/settings-ref.ts` (the reader and the
filter; beside `api-docs.ts`, which would have gone over 500 lines) and its
test. Changed: `web/src/parts/api/controller.ts`, `draw.ts`, `api.css`,
`controller.test.ts`; `web/tests/api-docs.spec.ts`; `web/dist`;
`not-yet-built.txt` (E-2.4 keeps only `/docs`).

**Tests.** Node: `e2_4_settings_reference_rows_from_the_schema`,
`e2_4_settings_reference_marks`, `e2_4_settings_filter`,
`e2_4_the_settings_reference_is_read_once_with_the_description`,
`e2_4_a_schema_that_cannot_be_read_leaves_the_routes_working`; the panel
test now also checks that the schema is never asked for. Browser
(`api-docs.spec.ts`, for the conductor to run):
`e2_4_e2_3_the_settings_reference_shows_every_setting_with_its_kind_default_effect_and_marks_in_a_browser`,
`e2_4_the_settings_filter_keeps_rows_with_every_word_and_says_when_nothing_matches_in_a_browser`.

**Left.** 16.43: `/docs` and "Open in a new tab ↗".

## Done: 38b part (milestone 16.43)

Feature 38b part e, the last: `/docs` and "Open in a new tab ↗".

**What the Gateway now does.** `GET /docs` gives the API reference page:
the same view as Settings > API (decision 512), alone on its own page, with
no title bar, menu, hardware pills or polling. It reads `/openapi.json` and
`/admin/schema` once, with the sign-in cookie. It is admitted like
`/config/` (decision 520, SPEC-QUESTIONS.md row 54): for this computer
only (403 from another computer), with no key needed for the page itself
and S-3.13's headers. Other websites are refused (S-3.18). Its HTML loads
only the Gateway's own files (`/config/docs.js`, `/config/docs.css`, the
icon). Without the cookie its reads get 401 and it shows S-20.3's
words, "This page isn't signed in to the Gateway. Open Settings from the
Gateway's tray icon. …" (decision 521). The route is in the OpenAPI
document (`get_docs_page`, tag Docs). On Settings > API in a browser,
"Open in a new tab ↗" (top right of the heading, as in the sketch) opens
`/docs` in a new tab. It is not shown on `/docs` itself, nor inside
Workshop's panel, which still shows only its one line.

**How it is made.** No view code is copied. The page's registry gains a
mark, `alsoOnDocs`, set on the notices and on the API section. The new
start `core/docs.ts` (called by `src/docs.ts`, which imports only core,
like `main.ts`) draws only the marked parts, telling them they are on
`/docs`. `build.ts` makes a second built-in entry for it (every
register.ts, then `docs.ts`), so `docs.js` holds the same parts as
`app.js`, about 0.4 MB more in the program (accepted by the conductor).
Its address is typed from the generated routes, so `tsc` checks that
`/docs` is documented.

**Files.** New: `web/src/docs.html`, `web/src/docs.ts`,
`web/src/core/docs.ts`, `web/src/core/docs.css`,
`web/tests/docs-page.test.ts`, `web/tests/docs-page.spec.ts`,
`crates/gateway-conformance/tests/docs/page.rs`. Changed:
`crates/gateway/src/docs/routes.rs`, `web.rs`, `http-access-tests.rs`,
`http-keyless-tests.rs` and `http-routes-tests.rs` (`/docs` added),
`web-tests.rs`; conformance `docs.rs`, `access.rs` and
`security/cross_site.rs`; `web/build.ts`, `core/registry.ts`,
`parts/api/` (`controller.ts`, `draw.ts`, `register.ts`, `api.css`,
`controller.test.ts`), `parts/notices/register.ts`; `docs/openapi.json`,
`web/src/types/routes.ts`, `web/dist`, `crates/gateway/README.md`,
`not-yet-built.txt` (E-2.4 goes; E-2.1 keeps `/mcp` and `/llms.txt`).

**Tests.** Inside: `e2_4_docs_is_this_computer_only`,
`e2_4_the_docs_page_is_packed_with_its_own_files_and_protections`, plus
`/docs` in the route table and in S-3.2's keyless list. Outside:
`e2_4_docs_page_has_the_settings_page_headers`,
`e2_4_docs_page_loads_nothing_from_another_site`,
`e2_4_s20_3_docs_opens_without_the_cookie_and_its_data_needs_it`,
`e2_1_docs_is_documented`, plus `/docs` in the cross-site test and in the
"no route shows a secret without the key" test. Node:
`e2_4_only_the_parts_marked_for_docs_show_there_the_frame_s_first`,
`e2_4_the_docs_page_draws_only_its_parts_alone_in_a_browser`,
`e2_4_open_in_a_new_tab_leads_to_docs_only_from_settings_in_a_browser`.
Browser (`web/tests/docs-page.spec.ts`, for the conductor to run, not run
yet): `/docs` alone with routes and settings and only its two reads;
without the cookie, S-20.3's words; "Open in a new tab" opens it; no button
inside Workshop's panel.

**Left.** Feature 38b is built. Still open from it: E-2.5's breaking-change
check (no release yet), `x-scope` (feature 27), `server.mcp_server`'s
entry, `/mcp` and `/llms.txt` (feature 39), About's version and license
(feature 35).
