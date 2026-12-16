# Plan: the owner's answers to sprint 13's list (milestones 14.1, 14.2)

Written 2026-11-23 (sprint 14) by the conductor. Decisions 397 and 398 in
OVERNIGHT-DECISIONS.md (read 368, 369, 377, 378, 379 too).

## 14.1 (feature 26): keys in headers and env show as "***" (decision 397)

- `GET /admin/config` shows every value of `[[endpoint]] headers` and every
  value of a `[[local_model]]` `env` as `"***"`, the same as other keys
  (decision 368's rules: an empty value shows `""`; a value that is a single
  `${NAME}` shows the reference as written). Names (header names, env
  variable names) stay visible.
- Same anywhere else the settings are shown as text or values: the
  settings view (`settings`), the pending review rows and change set, dry
  runs, refusal messages and `error.errors`, the change log when it comes.
- Round trip: sending `"***"` back for a header or env value keeps the
  value already there, under the same rule as other keys (decision 377: a
  header's value is kept only for the endpoint at the same address; an env
  value only for the same model entry). A literal `"***"` is never written.
  `env` still may not be changed by a staged write (13.3); sending it back
  as `"***"` counts as unchanged.
- Tests: an outside test with a marker value in a header and an env value,
  proving no route shows it; round trip keeps both.

## 14.2 (feature 26): `${NAME}` keys only by hand edit (decision 398)

- A staged write (`PUT /admin/config`, its dry run, and every later
  settings route) is refused (422, one problem per place, with a hint) if
  it puts a `${NAME}` reference into a key field (an endpoint's `api_key`, a
  header value, the web-search key, the Hugging Face token, or any other key
  field) where the current file (staged, else applied) doesn't already have
  that same reference for the same item at the same address.
- Kept: a reference already in the file, sent back unchanged for the same
  item at the same address (a round trip). A changed address with the
  reference still in it is refused (the reference would follow to a new
  place).
- Hand edits of `gateway.toml` keep working as before.
- Settings that are not keys (for example paths) are not affected.

## Done: 14.1 (milestone 14.1)

What the Gateway now does (feature 26, decision 397):
- `GET /admin/config` shows each value of `[[endpoint]] headers` and of a
  model's `env` as `"***"` (blank as `""`, a lone `${NAME}` as written);
  header and variable names stay. So do the `settings` entry
  `local_model.<name>.env`, the staged config in `GET /admin/config-pending`,
  the review's rows and a dry run's rows (each value `"***"` or null; a
  changed header still gets its row), and refusals (names only).
- Sent back, a header's `"***"` keeps the current value (staged, else on
  disk) for the same connection at the same address; at a new address the
  header is dropped (no problem, as with `api_key`); with nothing to keep it
  is a 422 problem (`endpoint.<id>.headers.<Name>: there is no saved value
  to keep`). An `env` value's `"***"` keeps the value on disk for the same
  model, so it counts as unchanged. A literal `"***"` in a header or `env`
  value is never written (refused).
- TOML error messages also hide header and `env` values (S-3.15).

Files: `settings/view/config.rs`, `view/report.rs`, `stage.rs` (+3 lines),
new `stage/hidden_values.rs`, `stage/checks.rs`, `stage/document.rs`,
`stage/review.rs`, `stage/review/rows.rs`, `stage/secrets.rs` (two helpers
shared), `settings/hide.rs`; tests beside them and in
`gateway-conformance/tests/config/hidden_values.rs` (new) and `view.rs`.

Left: the log does not yet hide header or `env` values by their text
(only keys); the change log is not built yet. 14.2 not started.

### Review fixes (14.1)

- Finding 1 (S-2.8): a review or dry-run row for a whole `headers` or
  `env` table (`endpoint.<id>.headers`, `local_model.<name>.env`) now says
  `"secret": true`, like other key rows; its values stay `"***"` or null
  with the names shown. Inside test `s2_8_header_and_env_rows_...` (seen
  failing first) and the outside `hidden_values` test check it.
- Findings 2 and 3: no change (for the owner). Proposed decisions 1-3
  accepted by the conductor.

## Done: 14.2 (milestone 14.2)

What the Gateway now does (feature 26, decision 398):
- `PUT /admin/config` and its dry run refuse (422 `config_write_rejected`,
  one problem per place in `error.errors`, pointing at the field, with the
  hint "References can only be written by editing gateway.toml by hand;
  send the key itself instead.") a `${NAME}` reference in a key that the
  current settings (the staged edit, else the file on disk) do not already
  hold for the same item at the same address. The keys: the Hugging Face
  token, the web-search key, each connection's `api_key` (one `${NAME}`
  and nothing else; other text there is a new key, saved encrypted and
  never resolved) and each header value (any `${` not written `$${`, since
  header values are written into the file and resolved).
- Refused: a new connection or web-search section with a reference,
  another reference in place of the one there, the reference under another
  connection's name, and the same connection (or web search) at a changed
  `base_url` with its reference still in it (before, it was silently
  dropped). Kept: a reference sent back unchanged (a round trip).
- `[server] api_key` and a model's `env` were already hand-edit only
  (S-2.11, S-11.24): that rule already refuses a reference added or
  changed there, and keeps one sent back (a test now shows it).
- Hand edits of `gateway.toml` work as before; settings that are not keys
  (paths, favourites) are not affected.

Files: new `stage/references.rs` (and its tests), `stage.rs` (+3 lines,
456), `stage/secrets.rs` (doc only); tests changed: `settings/apply-tests.rs`
(the reference is now hand-written), conformance `config/apply.rs` (a
favourite in place of the token) and `config/hidden_values.rs` (a move
without the reference); new conformance `config/references.rs`.

Left: nothing for 14.2. Settings routes built later (the endpoint routes,
the token route, E-1.6/E-1.7) must stage through the same check.

### Review fixes (14.2)

- Finding 2 (S-2.12, E-1.5): the checks' messages quoted values after
  `${NAME}` was resolved, so a dry run could read a variable back (for
  example a `[[model]]` named `${OPENAI_API_KEY}`). Now every value a
  reference gave is written back as the reference in every problem and
  note, at start-up (so the log too), in staging, dry runs and the apply's
  re-check, and in the TOML type error after resolving
  (`expand::used`/`written_back`, `Problems::rewrite`). Tests (seen
  failing first): inside `s2_12_a_check_message_never_shows_a_variables_value`,
  `s2_12_values_are_written_back_as_their_references`,
  `s2_12_a_staging_refusal_never_shows_a_variables_value`; outside
  `s2_12_a_refusal_never_shows_a_variables_value` (dry run, PUT and log).
  `settings.rs`' `checked_document` moved to the new `settings/checked.rs`
  (500-line limit).
- Finding 1 (decision 406): the rule now covers every setting, not only
  keys (this replaces "settings that are not keys are not affected"
  above). A reference is kept only at the same key, in the entry with the
  same label, at the same place in a list of values, and for a connection
  or the web search at the same `base_url`. In `api_key` and `token` only a
  lone `${NAME}` counts; elsewhere any `${` not written `$${`. Tests (seen
  failing first): inside `s2_7_staged_write_cannot_add_a_reference_to_any_setting`,
  `s2_7_staged_write_cannot_move_a_reference_in_any_setting` (plus
  `s2_7_a_reference_in_any_setting_sent_back_unchanged_is_kept`); outside
  `s2_7_staged_write_cannot_add_a_reference_to_any_setting`.
- Changed tests: the two outside apply-refusal tests (`config/apply.rs`,
  `config/errors.rs`) staged a new `${NAME}` favourite and removed `.env`
  before the apply. A hand-written reference can't fail that way (`.env`
  is loaded into the Gateway's environment at start), so they now stage a
  cache folder whose parent is removed before the apply (S-2.17).
- Finding 3: accepted as is, no change.
- Re-check fix 1: the lone-`${NAME}` rule was chosen by the key's name, so
  a header named `token` or `api_key` (`Bearer ${X}`) slipped through. It
  now applies only at the three key places, found by position (`hf.token`,
  `tools.web_search.api_key`, `endpoint[].api_key`); header values always
  take the any-`${` rule.
- Re-check fix 2 (decision 406 for online models): a `[[model]]` whose
  `endpoints` changed, or one of whose connections is at another address
  (or gone), holds no reference in place; any reference in it is refused.
  An entry with no references is not affected.
- Tests (each seen failing first): inside
  `s2_7_a_header_named_like_a_key_takes_any_reference`,
  `s2_7_changing_a_models_connections_moves_its_references`; outside
  `s2_7_a_header_or_an_online_model_cannot_move_a_reference`. The outside
  file now has an online model with a reference, so the move test expects
  its `upstream` too. Proposed decision (c), same position in a list, was
  accepted; review finding 2's guess-testing through messages goes on the
  later list.
