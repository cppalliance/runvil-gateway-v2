# Plan for sprint 18, security: feature 27 Security extras (item 7f), the scoped keys from 37, and the Secrets and Security screens (part of 35)

Draft by the plan helper, 2026-11-27; not yet accepted. Spec read at
gateway-spec `0441649`. Sources: ROADMAP-ORDER.md ("Today's sprints",
sprint 18; item 7f), ROADMAP-MENU.md 27, 35, 37; SPEC.md S-2.31, S-3.1,
S-3.12 to S-3.22, S-20.23 to S-20.25; ENHANCEMENTS.md E-1.15 to E-1.19,
E-2.2, E-3.5, E-3.6; not-yet-built.txt; the owner's mock (the gist); decisions
409 and 479; sketches/MISSING-FROM-MOCK.md.

## In short (for the owner)

The Gateway gets: security headers on every answer; a list of websites you
choose that may call it from a browser; a way for an app to check it is
talking to the real Gateway before sending its key; several named keys, one
per program, each with an expiry date and a power level ("read", "stage" or
"admin"), revocable one at a time; and, last, the optional public address
through Cloudflare (off unless you turn it on). On the page: Settings >
Secrets and Settings > Security. Your mock has a Secrets page (a rail item)
but not most of what the spec puts on it, and has no Security screen at all,
so **one sketch comes first**; the screens wait for your OK while everything
behind them is built. Nine milestones, 18.1 to 18.9. Five questions for you.

## Already there (no work)

- The route table (`crates/gateway/src/http/registry.rs`): each route names
  its `Access` kind; the gate (`http.rs` `checked`) runs Host check, route
  lookup, this-computer check, cross-site check (`http/trust.rs` `origin`,
  S-3.18 for the Gateway's own address only), then the key check
  (`http/key.rs`, constant time, the Gateway's key only). `Credential` (Key,
  Cookie, Nothing) reaches each handler.
- `[server] cors_origins` and `public_tunnel` are read and checked
  (`settings/keys/sections.rs`, `settings/values.rs`), with no effect yet.
- S-3.12 (no `Access-Control-*`, OPTIONS 405), S-3.13 (the page's own
  headers), S-3.14 and the key masking of S-21 (`log/mask.rs`) are built.
- The change log (`settings/change_log`, E-1.19) and `staged_by` (E-1.15)
  know `page`, `gateway_key` and `file`; the safe writer (S-2.33) is shared.
- The secret routes (`GET /admin/secrets`, `PUT`/`DELETE
  /admin/secrets/{name}`, E-1.14), `GET /admin/env`, `/admin/hf/token`,
  `/admin/endpoints*` exist: the Secrets screen needs **no new route**.
- Try it (`web/src/services/try-it.ts`) already refuses routes whose input
  is a key. Settings sections sign themselves up (`registerPart`, slot
  `settings`; `web/src/screens/settings/register.ts`).
- Libraries already in use: `sha2`, `hmac`, `rand`, `subtle`. **No new
  library.** `cloudflared` is a program the Gateway downloads (Apache-2.0,
  to be recorded in the proposal of 18.6, R-10).

## Rules for every milestone

- **Every new route:** S-3.18 runs before it (the gate does it; each new
  route gets a cross-site outside test anyway); its JSON body is read through
  `http/body.rs` (size limit, 60 s read limit); it calls no other server.
  Only 18.6 calls out (the `cloudflared` download, with the same connect and
  stall limits as the llama.cpp download, and a 30 s limit for the tunnel to
  report its address).
- **Key safety, checked by tests in each milestone that touches keys:** a
  named key is shown in full only in the create answer; never in
  `gateway.log`, model server logs, any error message, the request monitor,
  the log export ZIP, `GET /admin/config`, the change log, an export, the
  OpenAPI examples or Try it. `api-keys.toml` holds only the SHA-256 hash.
- Tests first and seen failing; names start with the spec ID; inside tests
  plus outside tests in `crates/gateway-conformance/tests/security/` (new
  files named below); `api-keys.toml` and `cloudflared/` added to the test
  safeguard (`safeguard.rs`) so a test touching the real ones fails.
- Merging for pushes (about 20 minutes each): 18.1+18.2 and 18.3+18.4 may
  share a push; 18.5 and 18.6 may not (18.6 waits for question 3).

## Milestones

### 18.1 (feature 27): security headers and chosen websites
- **What:** every answer (routes, refusals, bare 403s, 404/405, streams,
  the page) gets the four S-3.20 headers, added once in `http.rs`
  `dispatch` without doubling the page's own. The allow-list: a listed
  `Origin` passes S-3.18, gets `Access-Control-Allow-Origin` and `Vary:
  Origin`; an `OPTIONS` preflight from it answers 204 with S-3.19's headers;
  others keep 405. Keyless trust and the cookie never apply to a listed
  site. The S-3.18 refusal now names `server.cors_origins` (D-124 ends).
  The list takes effect at apply (held like `request_limit`).
- **Files:** `http.rs`, `http/trust.rs`, `http/gate.rs`, the apply path in
  `settings/apply*` (reload the list). Split `http.rs` if it passes 500.
- **Tests:** inside `http-origin-tests.rs` (listed, unlisted, `null`,
  empty, cookie from listed site refused, keyless from listed site refused);
  outside `security/headers.rs` (one sample of every kind of answer) and
  `security/allow_list.rs` (stage, apply, preflight 204, ACAO, a route for
  this computer still refuses another computer).
- **Lines removed:** S-3.20, S-3.19. S-3.18 shortened to "the public address
  (S-3.21)". S-2.31 shortened to `public_tunnel`.

### 18.2 (feature 27): named keys and the identity proof
- **What:** `POST/GET /admin/api-keys`, `DELETE /admin/api-keys/{id}`
  exactly as S-3.16 (this computer only, key or cookie; list problems,
  E-1.5); keys `rvgw-` + 48 hex from `rand`; `<home>/.runvil/api-keys.toml`
  through the safe writer; the key check compares the SHA-256 of a
  presented key with every stored hash in constant time; expired: 401 "This
  API key has expired."; revoked: the wrong-key 401. `POST /admin/identity`
  (S-3.17): HMAC-SHA256 of the challenge with the Gateway's key, `pid`,
  `version`; keyless on S-3.2's conditions, this computer only.
  The `rvgw-` shape joins the masking of S-21.13 (proposed decision 2).
- **Files:** new `auth/named_keys.rs` (+ `-tests.rs`, routes in
  `auth/routes.rs` or `auth/named_keys/routes.rs`), `auth/identity.rs`,
  `http/key.rs`, `http.rs` (a `Credential` for a named key),
  `log/mask.rs`, `log/monitor*` (shape masking), `safeguard.rs`.
- **Tests:** inside: hash only in the file, constant-time compare,
  expiry, revoke takes effect at once, write failure 500
  `config_write_error` changes nothing, HMAC known vector; outside
  `security/named_keys.rs` (create, use as Bearer and `x-api-key`, list
  shows no key, revoke, expired, 404 `api_key_not_found`, 400s, 403 from
  another computer, the key absent from `gateway.log`, `GET /admin/config`
  and the log export) and `security/identity.rs` (proof checks, keyless,
  400s); `http-keyless-tests.rs` gains `/admin/identity`.
- **Lines removed:** S-3.16, S-3.1, S-3.17, S-2.33; S-3.15 if the builder
  confirms the cookie and `/auth?key=` parts are done (else shortened).
  S-3.2 and S-3.4 lose `/admin/identity` and the named-key routes.

### 18.3 (feature 37, scoped keys): scopes and the gate
- **What:** `scope` on create (`read`, `stage`, `admin`; none = `admin`),
  in the create answer and list rows; `last_used_at` per key (proposed
  decision 4). Each `Route` gains its least scope; the gate refuses before
  the route runs with 403 `api_key_scope_refused` and E-1.18's message; a
  `?dry_run=true` staging write counts as `read`. The Gateway's key and the
  cookie are `admin`. Only `admin` may use the named-key routes and apply
  (E-1.16). No key of any scope reaches `/admin/logs*`, `/admin/requests*`
  (already cookie-only). OpenAPI gets `x-scope` from the same field (E-2.2;
  run `cargo xtask docs`, web typecheck).
- **Files:** `http/registry.rs` (+ `operation.rs`), every `routes.rs` (one
  field each), `http.rs`, `auth/named_keys.rs`, `docs/openapi.json`.
- **Tests:** inside `registry-tests.rs`: every route's scope matches the
  E-1.18 table (all GET/HEAD `read` but the named-key and log routes; the
  listed POST checks `read`; staging writes `stage`; the rest `admin`);
  outside `security/scopes.rs` (a read key: GET yes, stage no, apply no;
  a stage key: stage yes, apply no, create key no; dry run with a read key).
- **Lines removed:** E-1.17, E-1.18, E-2.2. E-1.16 shortened to E-3.6.

### 18.4 (features 37 and 27): what a stage key may stage, and the change log
- **What:** a `stage` key's write holding new key text is refused (E-3.5);
  `POST /admin/endpoints/{id}` from a `stage` key stages the connection with
  its key `missing` and the review marks `needs_secret` (S-16.27, E-1.15);
  a `stage` key may revert only when every staged change is its own
  (E-3.6, proposed decision 5); `staged_by` and the change log show
  `named_key` with its name; `api_key_create`/`api_key_revoke` entries with
  id, name, scope; `GET /admin/config-log` open to `read` (E-1.19).
- **Files:** `settings/stage/review/by.rs`, `settings/change_log*`,
  `settings/resources/endpoints*`, `settings/resources/secrets*`,
  `settings/apply*` (revert), `auth/named_keys.rs`.
- **Tests:** inside per rule; outside in the existing `config` and
  `online` files plus `security/scopes.rs` (a stage key cannot send a key
  through any of `PUT /admin/config`, the section routes, the secret routes,
  endpoints; the log never holds a key).
- **Lines removed:** S-16.27, E-1.16. Shortened (the agent-tool parts stay
  for feature 39): E-1.5, E-1.6, E-1.15, E-1.19, E-3.5, E-3.6.

### 18.5 (feature 27): the public address, its listener (stand-in only)
- **What:** a third listener kind, `Public`, on its own loopback port: always
  the key, never keyless trust, never the cookie, this-computer routes 403,
  only the public name in `Host` (S-3.22, S-3.4, S-3.5); its origin passes
  S-3.18 while running. The tunnel runs a program found at a path given by
  the tests (the stand-in `fake-cloudflared` in `gateway-fakes`), reads its
  address, reports `state`/`address`/`error` in `GET /admin/config`
  (S-2.6); turning it on without the cookie: 403 `sign_in_required`;
  stops at apply-off and at shutdown (S-1.24). **Needs question 4 first**
  (where its code lives).
- **Tests:** inside listener tests; outside `security/public_address.rs`
  with the stand-in only (never a real tunnel, REQUIREMENTS.md).
- **Lines removed:** S-3.22, S-3.18; S-3.4/S-3.5/S-2.6/S-2.31 shortened.

### 18.6 (feature 27): downloading `cloudflared`
- **What:** the first turn-on downloads Cloudflare's official release into
  `<home>/.runvil/cloudflared/`, checked against its published checksum,
  then 18.5's runner uses it; failures give 500 `apply_reload_failed` and
  write nothing. Tested with `fake-github` only. **Waits for question 3.**
- **Lines removed:** S-3.21.

### 18.7 (features 27 and 35): the page's parts behind the scenes
- **What:** `web/src/services/secrets.ts` (rows from `/admin/endpoints`,
  `/admin/hf/token`, `/admin/config`, `/admin/env`, as S-20.23 lists, and
  the save calls) and `web/src/services/security.ts` (the allow-list and
  public address data), unit tests only; no screen. Try it: `POST
  /admin/api-keys` gets "No Try it here: its answer holds a new key, and
  keys are never shown on this page." (`try-it.ts` fixed list).
- **Tests:** `*.test.ts` (node), `try-it-guard.test.ts` extended;
  `npm run build`, `cargo xtask web-check`.

### 18.8 (feature 35): Settings > Secrets (after your OK on the sketch)
- Built from the approved sketch: S-20.23 exactly; the box is a hidden-text
  field cleared when the answer comes; saving stages (the bar).
- **Tests:** browser `tests/secrets.spec.ts` (the typed key is not in the
  page, storage, the request monitor or `gateway.log` afterwards; panel
  mode; HF_TOKEN lines). **Lines removed:** S-20.23; S-20.29 shortened.

### 18.9 (feature 27/35): Settings > Security (after your OK on the sketch)
- What question 1 settles; browser `tests/security.spec.ts`. No spec ID of
  its own (S-20.25's public-address part, if moved here).

## The sketch needed first: `sketches/settings-secrets-security.html`

Not in your mock (it has the Secrets rows, their chips and the "＋ Add key" /
"Replace" buttons, as a rail item). One clickable page, mock style, showing:
- **Secrets** as a section under Settings (not a rail item), with the new
  note "API keys for online providers and services. The Gateway keeps them
  encrypted and never shows them again."
- The hidden-text box that "＋ Add key" and "Replace" open, with Save
  (staged into the "changes not applied" bar) and a refusal message.
- What "＋ Add a key" offers (the rows without a key).
- The Hugging Face token row and the web search key row beside the
  connections; the "Enter again" chip.
- "From the environment variable <NAME>"; "Set by the environment variable
  HF_TOKEN"; "A saved token is kept but not used while HF_TOKEN is set" with
  Remove.
- The read-only `.env` list below: name, set or not, hint, settings using it.
- **Security** (nothing in the mock): "Allowed websites" (the list, add by
  typing an origin, the bad-origin message, remove, staged); "Public
  address" (the switch, state off/starting/running/failed, the address with
  Copy, the error, a plain warning, and in Workshop's panel "Turn this on
  from Settings opened from the tray."); and, only if you say yes to
  question 2, "Named keys" (rows: name, hint, scope, created, expires,
  expired mark, last used, Revoke asking first; "＋ New key": name, scope,
  expiry, then the key shown once with Copy and "You won't see it again").

## Proposed decisions (each easy to change later)

1. Security headers are added in one place for every answer; the page's
   own stricter headers (S-3.13) stay as they are, never doubled.
2. Named keys (`rvgw-` + 48 hex) are hidden by their shape in the logs,
   the export and the request monitor, since the Gateway keeps only their
   hash and cannot hide them by value (S-3.15 needs it).
3. A named key's id is 16 random hex digits; names may repeat.
4. `last_used_at` is kept in `api-keys.toml`, written at most once a minute
   per key; a failed write only logs a warning.
5. E-3.6 (a stage key reverts only its own changes) is built now with
   stage keys, not with feature 39, so a stage key can never drop your
   staged changes; only its agent tool waits for 39.
6. The identity route is open to every scope (it changes nothing and
   keyless callers may use it).
7. Try it never runs "create a named key" (its answer holds a key).
8. Capabilities (E-1.20) stays with sprint 20 ("the last pieces of 37").

## Questions for you (recommendation first)

**Answered (the owner, 2026-11-27, evening): yes to all five
recommendations**, recorded as decisions 615 to 619 in order: 615
Security holds the allowed websites and the public address; 616 a
named-keys screen now, on Security; 617 the builder may read Cloudflare's
public `cloudflared` release page and quick-tunnel docs, only for the file
names, the checksum and the address line (CLAUDE.md's reading list); 618 a
new code area `tunnel`; 619 the identity proof is keyless from this
computer always (SPEC-QUESTIONS.md row 60). 18.5 and 18.6 no longer wait.

1. **What goes on Settings > Security?** Recommend: allowed websites and the
   public address (moved here from Settings > Gateway, where S-20.25 puts
   it); trust and home-network settings stay in Gateway.
2. **A screen for named keys now?** You put it on the later list (decision
   409) before adding Security (479). Recommend: yes, on Security, since
   without it keys can be made only by a program.
3. **May the builder read Cloudflare's public `cloudflared` release page and
   its quick-tunnel docs** (only for the file names, the checksum and the
   line that reports the address)? Not on the allowed list. Recommend yes;
   until then 18.6 is not built.
4. **A new code area `tunnel`** for the public address (download and
   running `cloudflared`), beside `llama`? Recommend yes (CLAUDE.md asks
   for your OK on a new top-level area).
5. **The identity proof when "trust programs on this computer" is off:**
   S-3.2 lets it in keyless only with trust on, S-3.17 says it never needs a
   key. Recommend: keyless always from this computer (S-3.17's intent), and
   a line in SPEC-QUESTIONS.md.

## Later list (not built)

- A limit on how many named keys there may be; renaming a key.
- Capabilities `GET /admin/capabilities` (E-1.20): sprint 20.
- Agent tools' parts of E-1.19, E-3.5, E-3.6 (`via: mcp`, `discard_changes`):
  feature 39.
- Showing each route's scope on the API page (beyond `x-scope` in the file).

## Conductor's notes (2026-11-27, end of the day)

- 18.1 was planned in detail by its builder but not started (not enough
  time left for a build, review and push before 6:30 PM). Its plan, for the
  next builder: `[server] cors_origins` read into the settings and held in
  the Gate, replaced at apply like `request_limit`; a listed Origin passes
  S-3.18, never gets keyless trust or the cookie; an `OPTIONS` from a listed
  site to a served path answers 204 with S-3.19's headers (a this-computer
  route still gives another computer its bare 403); the four S-3.20
  headers added in `respond` only where missing; route-set
  Access-Control-* headers removed; a listed site gets its own origin back
  in Access-Control-Allow-Origin plus `Vary: Origin`; the S-3.18 refusal
  names `server.cors_origins` (about 10 test files and the README
  updated). Workshop's proxy passes only status, Content-Type and body
  (C-8.4), so nothing there breaks.
- Proposed by that builder, for the conductor to decide: a listed origin
  matches as written, letter case ignored, a default port not treated as no
  port; any `OPTIONS` from a listed site counts as a preflight.
- The owner's questions 1 to 5 above are answered (decisions 615 to 619).

## Done: security headers and chosen websites (milestone 18.1)

What the Gateway now does (feature 27):
- Every answer (routes, refusals, bare 403s, 404, 405, streams, the page
  and its files, the sign-in redirect, preflights) carries
  `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`,
  `X-Frame-Options: DENY` and `Permissions-Policy` (S-3.20), each added
  once, only where missing, so the page's own (S-3.13) are not doubled.
- `[server] cors_origins` is read and held in the Gate, replaced at apply
  (like `request_limit`). A listed `Origin` (matched as written, letter
  case ignored; `http://a.com:80` is not `http://a.com`) passes S-3.18 and
  its replies, refusals included, carry its origin in
  `Access-Control-Allow-Origin` plus `Vary: Origin`; never
  `Access-Control-Allow-Credentials`. Any `OPTIONS` from a listed site to
  a path a route serves answers 204 with S-3.19's headers; a path with a
  route for this computer only still gives another computer its bare 403;
  unlisted `OPTIONS` keep 405; a listed site's preflight to a path no
  route serves gets the plain 404 (the Gateway's choice: S-3.19 does not
  say).
- A listed site must send the key: the sign-in cookie and keyless trust
  never apply to it. The Gateway's own address stays its own even if
  listed, so the page keeps working.
- Any `Access-Control-*` header a route's answer carries is removed; only
  a listed site gets one (S-3.12).
- The S-3.18 refusal now names the setting: `Requests from <origin> are
  not allowed: add it to server.cors_origins to let that website call the
  Gateway.` (D-124 ends).

Files: `http.rs`, new `http/sites.rs` (allow-list, headers, preflight;
a new file inside the `http` area), `http/trust.rs`, `http/gate.rs`,
`http/registry.rs`, `http/error.rs`, `settings.rs`, `settings/server.rs`,
`settings/apply/effects.rs`, `startup.rs` (a `VERSION` constant keeps
`serving` under clippy's line limit), `crates/gateway/README.md`; tests in
`http-origin-tests.rs`, `http-tests.rs`, `http/sites.rs`,
`settings/checks-tests.rs` and the S-3.18 message in four other inside
test files; outside `security/headers.rs`, `security/allow_list.rs`
(wired in `security.rs`), message updates in `security/cross_site.rs` and
`page.rs`. `not-yet-built.txt`: S-3.19 and S-3.20 removed; S-3.18 and
S-2.31 shortened to the public address; "the headers of S-3.20" dropped
from S-8.2.

Left: the public address (S-3.21, S-3.22: milestones 18.5, 18.6). That a
this-computer route refuses another computer's preflight is tested inside
only (an outside test would listen where other computers can reach it).
The Settings > Security screen for the list waits for the sketch (18.9).

## Done: named keys and the identity proof (milestone 18.2)

What the Gateway now does (feature 27):
- `POST /admin/api-keys` makes a named key at once (not staged): `rvgw-`
  and 48 random hex digits, shown only in that 201 answer (sent with
  `Cache-Control: no-store`). `GET /admin/api-keys` lists id, name, hint,
  created, expiry and `expired`, oldest first, never a key or its hash.
  `DELETE /admin/api-keys/{id}` revokes one at once (404
  `api_key_not_found` for an unknown id). This computer only, key or
  cookie; their 4xx list problems (E-1.5).
- `<home>/.runvil/api-keys.toml` holds only each key's SHA-256 hash, with
  id (16 random hex digits; names may repeat), name, hint, creation time
  and expiry, written through the safe writer (S-2.33). A failed write is
  500 `config_write_error` and changes nothing. A file that cannot be read
  at start is left as it is: no named key works, and making or revoking
  one is refused until it is fixed (the Gateway's choice).
- A named key works wherever the Gateway's key does, as a bearer header or
  `x-api-key`; it is hashed and compared in constant time with every
  stored hash. Expired: 401 `This API key has expired.`; revoked: 401
  `Incorrect API key provided.` (S-3.1, S-3.16). The log routes stay the
  page's (S-21.2). Until 18.4, a named key's staged changes show
  `staged_by` as the Gateway's key.
- `POST /admin/identity` answers `{"proof", "pid", "version"}`: proof is
  HMAC-SHA256 of the challenge (16 to 512 characters) keyed with the
  Gateway's key. From this computer it needs no key whatever
  `trust_loopback` says (decision 619): a new access kind,
  `ThisComputerKeyless`; a key that is presented is still judged, and a
  listed website must send the key. Other computers: bare 403.
- Named keys are hidden by their shape (`rvgw-` and 16 or more key
  characters) in `gateway.log`, model server logs, the export and the
  request monitor (proposed decision 2).
- `api-keys.toml` is a place the test safeguard checks.
- 18.1 follow-ups: S-3.12 tests (inside and outside: a route's or a
  provider's own `Access-Control-*` headers never pass; `OPTIONS` 405 with
  none); a streamed chat sample in the outside S-3.20 test; no
  `Access-Control-Allow-Credentials` on a listed site's refusals.

Files: new `auth/named_keys.rs` (+ `-tests.rs`), `auth/named_keys/routes.rs`
(+ `routes-tests.rs`), `auth/identity.rs` (+ `-tests.rs`),
`auth/identity/routes.rs`, `auth/examples/*.json`; `auth.rs`, `http.rs`,
`http/key.rs`, `http/registry.rs`, `http/gate.rs`, `http/error.rs`,
`chat.rs`, `docs/openapi.rs`, `log/mask.rs`, `log/mask/shapes.rs`,
`startup.rs`, `startup/services.rs`, `startup/places.rs`,
`startup/places/files.rs`, `crates/gateway/README.md`; tests in
`http-tests.rs`, `http-keyless-tests.rs`, `http-routes-tests.rs`,
`docs-tests.rs`, `log/mask-tests.rs`, `startup/places-tests.rs`,
`startup/safeguard-tests.rs` (one place more); outside `access.rs` (the
identity proof is keyless),
`security/named_keys.rs`, `security/identity.rs`, `security/headers.rs`
(S-3.12), `security/allow_list.rs`, and `security/provider.rs` (the fake
provider helper, split from `security.rs` for the 500-line limit).
`docs/openapi.json` and the page's types regenerated.
`not-yet-built.txt`: S-3.12, S-3.1, S-2.33 removed; S-3.16 and S-3.17
shortened to the inside-only 403 (and, for S-3.16, the owner-only file on
Linux and macOS); `POST /admin/identity` dropped from S-3.2; named keys
dropped from S-3.15 and E-1.5.

Left: scopes and `last_used_at` (18.3); `named_key` as `staged_by` and the
change log entries (18.4); Try it refusing `POST /admin/api-keys` (18.7);
the named-keys screen (after the sketch). S-3.15 keeps its line: the
cookie and provider keys look hidden by value already, but the `.env`
values and `/auth?key=` are not done.

Fixes after the 18.2 review:
- Try it never runs `POST /admin/api-keys`: "No Try it here: its answer
  holds a new key, and keys are never shown on this page." (pulled forward
  from 18.7; `web/src/services/try-it.ts` fixed list, `NO_TRY.newKey`;
  `web/tests/try-it-guard.test.ts` now lists the four new routes).
- Outside test: a chat sent with a named key, its prompt holding the key
  and the provider's reply holding an `rvgw-` string, never shows either in
  the request monitor (`security/named_keys.rs`).
- `api-keys.toml` with two keys sharing one id counts as unreadable: no
  named key works, making or revoking is refused, the file is kept, and a
  warning is logged.

## Done: scopes and the gate (milestone 18.3)

What the Gateway now does (feature 37, scoped keys):
- `POST /admin/api-keys` takes `scope` (`read`, `stage` or `admin`; left
  out or null is `admin`; anything else 400 at `/scope`). The create
  answer and each list row show `scope`; each row also shows
  `last_used_at`: when the key last got a request through, to the minute,
  or null. Keys written before scopes read as `admin`.
- `last_used_at` is kept in `api-keys.toml` and saved at most once a
  minute per key, off the request's path (a background write); a failed
  write only logs a warning (decision 4).
- Every route names its lowest scope (`none`, `read`, `stage`, `admin`).
  After the key check, a named key below it gets 403
  `api_key_scope_refused`, `This API key's scope (<scope>) does not allow
  this: <METHOD> <route pattern>.`, before the route runs. The Gateway's
  key and the sign-in cookie are `admin`. `?dry_run=true` on a staging
  write needs only `read`; a query whose field names are written with `%`
  or `+` is never taken for a dry run, so the gate never sees a dry run
  where the route sees a write. A refused request does not count as a use.
- As E-1.18 says: GET/HEAD and the read-only checks are `read` (not the
  named-key list or the log routes); staging writes and the revert are
  `stage`; the secret routes (`/admin/secrets/{name}`, `PUT`/`DELETE
  /admin/hf/token`), apply, named keys, loads, downloads, `/shutdown`
  and the rest are `admin`; the identity proof, `/health`, the sign-in
  link and the routes keyless trust may let in are `none` (decision 6).
- The OpenAPI document gives each operation `x-scope` from the same field;
  `cargo xtask` checks it.

Files: `http/registry.rs` (`Scope`, the route's `scope`), new
`http/scope.rs` (the check), `http.rs`, `http/key.rs`, `http/error.rs`,
every `routes.rs` (one line each), `auth/named_keys.rs` (split: new
`auth/named_keys/file.rs` holds reading and writing the file, a file inside
the same area), `auth/named_keys/routes.rs` and its examples,
`docs/openapi.rs`, `xtask/src/openapi_check.rs`; `docs/openapi.json` and
the page's types regenerated. Tests: inside `http/registry-tests.rs`
(every route's scope against E-1.18's table), `http/scope.rs`,
`auth/named_keys-tests.rs`, `auth/named_keys/routes-tests.rs`; outside
new `security/scopes.rs`. `not-yet-built.txt`: E-1.17, E-1.18, E-2.2
removed.

Left: capabilities (E-1.20, sprint 20); showing scopes on the API page
and the named-keys screen (after the sketch).

## Done: what a stage key may stage, and the change log (milestone 18.4)

What the Gateway now does (features 37 and 27):
- A named key below `admin` can never send a key. Any staging write
  (`PUT /admin/config`, the section routes, the resource routes, dry runs
  included) holding new key text, that is not `"***"`, not a `${NAME}`
  reference, not blank and not null, in `server.api_key`, `hf.token`,
  `tools.web_search.api_key`, a connection's `api_key` or a connection's
  header value, is refused with 403 `api_key_scope_refused`, `Keys can't
  be sent with this API key: the owner enters keys on the Settings page.`,
  each place listed, before anything else is checked: the text is never
  staged, logged or written. The secret routes are `admin` only.
- `POST /admin/endpoints/{id}` from such a key stages the connection with
  its key missing instead of the "an API key is needed" or "changing the
  address clears its key" 400s; with `api_key` it is the 403 above.
- The review marks every row of a connection that will have no key once
  applied `needs_secret: true` (E-1.15).
- `staged_by` and the change log's `by` name a named key:
  `{"kind": "named_key", "name": "<its name>", "via": "admin_api"}`. The
  staged edit's record also keeps the key's id and scope (never answered).
- A key below `admin` may revert only when every staged change's
  `staged_by` is that same key (by id); otherwise 409
  `config_staged_by_others`, `Some staged changes were made by someone
  else: ask the owner to review or revert them.`, nothing reverted. Such
  a revert never cancels an apply in progress (decision 5).
- The change log has `api_key_create` and `api_key_revoke` entries with
  the key's `id`, `name` and `scope`, who did it and no changes. They keep
  no digest of `gateway.toml`, so a hand edit is still noticed.
  `GET /admin/config-log` is open to `read` keys.

Files: `settings/stage/review/by.rs`, `settings/stage/review.rs`
(`needs_secret`), `settings/stage/review/rows.rs`, new
`settings/stage/keys_sent.rs` (+ `-tests.rs`), `settings/stage.rs`,
`settings/stage/routes/write.rs`, `settings/stage/routes/revert.rs`,
`settings/resources/endpoints.rs` (+ new `endpoints/stage_key-tests.rs`),
`settings/resources/endpoints/routes.rs`, `settings/change_log.rs`,
`settings/change_log/routes.rs`, `settings/view.rs`,
`auth/named_keys/routes.rs`, and the callers of `By::of` (now given the
request's extensions). Tests: inside `by-tests.rs`, `keys_sent-tests.rs`,
`stage_key-tests.rs`, `change_log-tests.rs`, `revert.rs`; outside new
`security/stage_keys.rs`. `not-yet-built.txt`: S-16.27 and E-1.16
removed; E-1.6, E-1.15, E-1.19, E-3.5 and E-3.6 shortened to their agent
parts (feature 39).

Left: the agent tools' parts (`via: mcp`, `discard_changes`, tools taking
no key: feature 39); the Review screen's "Needs an API key" line (with the
Secrets screen).

Fixes after the 18.3/18.4 review:
- A dry run lowers a route to `read` only when the route takes one (its
  description lists `?dry_run=`; `Route::takes_dry_run`). `POST
  /admin/config-revert` takes none, so a read key's
  `POST /admin/config-revert?dry_run=true` is the scope 403 and nothing
  is reverted; a registry test checks every `stage` route but the revert
  takes a dry run.
- `api-keys.toml` is written outside the lock every named-key request
  takes: writes take a separate write lock first, one at a time, each
  from the keys as they are once it holds it, so a slow disk holds up
  only other saves and no write lands out of order.
- `POST /admin/endpoints/{id}` from a stage key refuses only new key text
  (E-3.5); `"***"`, a `${NAME}` reference and null go on to S-16.27's own
  rules.
- A background save of when keys were last used never makes the state
  folder again if it was removed meanwhile (it only warns); found because
  a test's temporary folder came back after the test ended.

## Done: the public address (milestones 18.5 and 18.6)

What the Gateway now does (feature 27):
- `[server] public_tunnel` (off by default) gives the Gateway a temporary
  public address: it runs Cloudflare's `cloudflared` as a quick tunnel
  (`tunnel --no-autoupdate --url http://127.0.0.1:<port>`) to a loopback
  listener used for nothing else, and takes the first
  `https://<name>.trycloudflare.com` it prints (30 s limit).
- Only the owner turns it on: staging (dry runs and imports included) or
  applying an edit that turns it on without the sign-in cookie is 403
  `sign_in_required`, S-3.21's message, nothing staged or applied. A key,
  a named key by its scope, or Workshop's panel may turn it off, or keep
  it on while staging something else. The first-run file never turns it
  on; nothing starts it by itself.
- Apply: turning it on starts it before anything is written (step 2);
  a failure is 500 `apply_reload_failed`, `the public address could not
  start: <reason>`, nothing written and the edit still staged; a write
  that then fails stops it again. Turned off, it stops at once. On in the
  file, it starts at each start (a failure leaves `failed`, a log line,
  and the Gateway serves on). If `cloudflared` ends later, `failed` with
  the reason and a log line; not restarted until the next start, or an
  apply by the owner.
- Through its listener every request needs the key (named keys by their
  scope), even `/health`; never the sign-in cookie or loopback trust;
  routes for this computer give a bare 403 (the identity proof included);
  only the public name is admitted in `Host` (letter case ignored, `:443`
  allowed). Every answer carries the S-3.20 headers. Its origin passes
  S-3.18 while it runs, with no cross-site permission and no cookie.
- `GET /admin/config`: `server.public_tunnel` adds `state` (`off`,
  `starting`, `running`, `failed`), `address` and `error`.
- It stops at the stop sequence (S-1.24, `startup/stop.rs`) and runs in a
  job object of its own whose handle only the Gateway holds, so it ends
  with the Gateway however the Gateway ends (tested by killing it).
- 18.6: the first turn-on downloads the latest release's file for this
  computer (`cloudflared-windows-amd64.exe`, `-386.exe`,
  `cloudflared-linux-amd64`, `-arm64`) from GitHub (`RUNVIL_GITHUB_API_URL`
  in tests) with llama.cpp's client limits, into
  `<home>/.runvil/cloudflared/download/`, checks it against the SHA-256 in
  the release notes' "SHA256 Checksums" list, and only then moves it to
  `<home>/.runvil/cloudflared/cloudflared.exe`; any failure leaves no
  program. Test builds never download from off this computer. The
  `cloudflared/` folder is a place the test safeguard checks.
- `cloudflared` is Apache-2.0, downloaded and run, never linked (R-10).

What was read for decision 617 (2026-11-28): github.com/cloudflare/
cloudflared/releases/latest (release 2026.11.2): the file names above and
the "SHA256 Checksums:" list, `<file name>: <sha256>` per line; and
Cloudflare's quick-tunnel page (developers.cloudflare.com, cloudflare-one
.../do-more-with-tunnels/trycloudflare/, both addresses): only the command
`cloudflared tunnel --url http://localhost:8080`; it does not quote the
line that reports the address, so the Gateway looks for the address on
any line.

Proposed decisions (approved by the conductor with the plan): the latest
release; the checksum from the release notes; the download counts within
the apply's 60 s limit (a download that finished and passed its check
is kept, with its record, even if the apply then answers late; one cut
short or failing leaves no program and no download folder); a failed
tunnel is started again only by an apply from the owner. Also: `:443` is
accepted in `Host`; `/health` needs the key through the public address
(the owner's rule for tonight).

Files: new area `tunnel.rs`, `tunnel/address.rs`, `tunnel/download.rs`,
`tunnel/run.rs`, `tunnel/listener.rs` (+ tests); `main.rs`, `http.rs`
(`Listener::Public`, key only, the `Host` check), `http/trust.rs`
(`Site::Public`), `http/gate.rs`, `http/error.rs`, `settings.rs`,
`settings/server.rs`, `settings/stage.rs`, `settings/stage/refusals.rs`,
`settings/stage/routes/write.rs`, `settings/apply.rs`,
`settings/apply/routes.rs` (step 2), `settings/apply/effects.rs`,
`settings/view/entries.rs`, `settings/view/report.rs`,
`settings/view/routes.rs`, `startup.rs` (`connections` made visible to the
area), `startup/services.rs`, `startup/stop.rs`, `startup/places.rs`,
`startup/places/files.rs`, `crates/gateway/README.md`; fakes: new
`fake-cloudflared` (`gateway-fakes/src/cloudflared.rs`), `fake-github`
gains `repo` and `releases/latest`; outside tests
`security/public_address.rs`, `security/public_download.rs`.
`not-yet-built.txt`: S-3.22 and S-3.18 removed, S-2.31 removed; S-2.6,
S-3.4, S-3.5 no longer name the public address; S-3.21 shortened to Linux
(untried) and macOS (its release is a `.tgz`).

Left: the Settings > Security screen's public-address part (18.9, after
the sketch); macOS and Linux.

Fixes after the 18.5/18.6 review:
- The address is taken only from a line that is no error line (no `ERR`,
  `error` or `failed`, and no quote before the address) and only when
  its name is one quick-tunnel label with a dash inside (never `api`,
  `www` or another one-word name), so a failure naming
  `https://api.trycloudflare.com` never shows `running` or admits that
  `Host`. The stand-in can print such lines first (`lines`).
- Through the public address the key is checked before any route is
  looked for: without a valid key every path and method is the 401,
  unknown paths, wrong methods, `OPTIONS` and routes for this computer
  included; with it, the usual 404, 405 and bare 403. There is no
  preflight and no cross-site permission through it (proposed decision:
  "no preflight through the public address"). Requests not naming the
  public address (HTTP/1.0 with no `Host`, an absolute target naming
  another host, two `Host` headers) are refused.
- The download trusts only GitHub: `RUNVIL_GITHUB_API_URL` is used only
  when it is on this computer (test builds: only then; release builds:
  else GitHub itself, with a warning); the file must be https on
  `github.com`, `objects.githubusercontent.com` or
  `release-assets.githubusercontent.com` (an address on this computer
  only with a stand-in API), and redirects are followed only there, at
  most 5. After a checked download its SHA-256 is recorded beside it
  (`cloudflared.exe.sha256`) and the program is checked against it
  before each start; missing, without a record or not matching, both are
  removed and it is downloaded again, checked. (llama.cpp's download
  honours any `RUNVIL_GITHUB_API_URL` in every build and follows
  reqwest's default redirects: the same gap, reported, not fixed.)
- Stopping never waits: `cloudflared` is ended at once by its job and
  handle (a thread looks for it to be gone), and a stop while it starts
  ends it at once instead of after the 30 s wait for the address.
- LATER.md: check `cloudflared`'s Windows signature; slow down repeated
  wrong-key tries from the internet.
- Files: `tunnel/address.rs`, `tunnel/download.rs`, `tunnel/run.rs`,
  `tunnel.rs`, `http.rs` (+ tests); `gateway-fakes` `cloudflared.rs`
  (`lines`, the record); outside new `security/public_requests.rs`, more
  in `public_download.rs`.
- Re-check fixes: a start that a stop overtook never lets go of a newer start's `cloudflared` (it is cleared only by its own, current start, under one lock with the new state), and a stop during the start-up start leaves the state `off` with no error (only a start that failed by itself is `failed`); hyper's bare 400 for a malformed request line through the public address is tested (no body).

## Done: the page's parts behind the scenes (milestone 18.7)

What the page now has (features 27 and 35), with no screen, menu item or
control yet (the sketch waits for the owner's OK):
- `web/src/services/secrets.ts` (Settings > Secrets, S-20.23): the rows
  read field by field from `GET /admin/endpoints` (each connection, its
  key's status and hint, its models), `GET /admin/hf/token` (set by
  `HF_TOKEN`: no box offered; a saved token kept beside it), `GET
  /admin/config` (the web search key's status and hint, a row only when
  `[tools.web_search]` is set up; a `${NAME}` written for any of the keys)
  and `GET /admin/env` (the `.env` list: name, set, hint, used by); the
  rows "＋ Add a key" offers. Saving stages: a connection's key through
  `POST /admin/endpoints/{id}` with only `api_key` (the connections'
  store), the Hugging Face token through `PUT`/`DELETE /admin/hf/token`
  with the revision read (read afresh when none is known), the web search
  key through `PUT /admin/config` (the settings stager). A blank key is
  never sent (the conductor's OK). A 412 says S-20.21's words; refusals
  come back for the screen to place.
- `web/src/services/security.ts` (Settings > Security, decisions 615 and
  616): the allowed websites in effect and staged, adding (surrounding
  spaces removed, already listed ignoring letter case: nothing staged) and
  removing one, staged through `PUT /admin/config`; an origin is checked
  exactly as the Gateway checks it, with S-3.19's words, so a bad one is
  never sent. The public address: on in effect and staged, `state`,
  `address` (while running), `error` (while failed), whether the page can
  turn it on (a browser, not Workshop's panel), and turning it on or off
  staged (the Gateway's 403 `sign_in_required` comes back as a refusal).
  Named keys: the list (always asked afresh), making one (the key handed
  to the caller in the outcome only; an answer the page can't read is
  never shown, as it may hold the key) and revoking one.
- Neither file keeps a key: a typed key goes only into the body of the
  call that stages it, never into an address, the browser's storage,
  cookies, the console or any state the services hold (tests watch all of
  these, and check the sources never name them).

Files: new `web/src/services/secrets.ts`, `secrets.test.ts`,
`security.ts`, `security.test.ts` (23 tests after the review fixes). Try it's refusal of `POST
/admin/api-keys` was already done in 18.2; `try-it-guard.test.ts` passes
unchanged. `not-yet-built.txt` unchanged: S-20.23 waits for its screen.

Left: the screens (18.9, 18.10) after the owner's OK on the sketch; a
store that asks again every 5 seconds, if the screens need one.

Fixes after the 18.7 review (no key leak found):
- A typed key that is `***` (spaces around it ignored) is treated like a
  blank one: nothing is sent (`empty`). The Gateway reads `***` as "keep
  the saved key" and would save it as a real Hugging Face token.
- In Workshop's panel, turning the public address on is refused by the
  page with S-20.25's words, "Turn this on from Settings opened from the
  tray.", and nothing is sent; turning it off still works there. The
  Gateway's 403 `sign_in_required` stays the second guard.
- A connection's key is now sent by the Secrets service itself (`POST
  /admin/endpoints/{id}` with only `api_key`), with the revision read
  afresh from `GET /admin/endpoints` just before, so a staging made since
  the screen's read (another key, another connection) never gives a
  spurious 412; the connections' store is asked again after a staging.
  Tests: the stale-revision case, two saves in a row, a real 412.

## The owner's answers of 2026-11-28 (night): decision 620

1. The Secrets and Security sketch (sketches/settings-secrets-security.html)
   is OK as drawn: build the two screens.
2. Local and home-network connections are not marked "Needs an API key"
   (needs_secret); SPEC-QUESTIONS rows 61 and 62 stay open for the spec side.
3. Yes: tighten the llama.cpp download like cloudflared's, as a small first
   item in sprint 19.
4. Slowing down repeated wrong-key tries through the public address must be
   built before the public address can be turned on; until then the public
   address stays unavailable (moved up from LATER.md).

Renumbered by the conductor: **18.8** the wrong-key slow-down (and the
public address unavailable until it is in place); **18.9** Settings >
Secrets; **18.10** Settings > Security.

## The owner's change of plan of 2026-11-28 (night): decision 621

1. Tonight: **18.8** locks the public address so it cannot be turned on
   (neither from the page nor by editing gateway.toml); then **18.9**
   Settings > Secrets; then **18.10** Settings > Security if it can be pushed
   by about 7:30 AM.
2. The demo for Vinnie (sketches/gateway-demo.html) is rebuilt with sprint
   18's screens as part of each screen's push. Its banner becomes "Demo with
   Mock Data" in white letters, with no orange strip (the owner, same night).
3. The wrong-key slow-down moves to sprint 19 as its first milestone (19.1);
   the public address stays locked until it is built. (The llama.cpp
   download tightening of decision 620 follows it in sprint 19.)
4. Everything pushed and handed over before 8 AM (the owner leaves with the
   laptop, without the network); no sprint 19 work tonight.

## Plan kept for sprint 19: the wrong-key slow-down (milestone 19.1)

The owner's rule (decisions 620 and 621; not in the spec): slow down
repeated wrong-key tries through the public address; the public address
stays locked until this is built. Planned in sprint 18 by a build helper,
approved by the conductor; no code written yet.

What it does:
- Only requests through the public address's listener
  (`Listener::Public`). The main and home-network listeners are unchanged.
- The caller is the address in `CF-Connecting-IP`, which Cloudflare adds
  to every request through the tunnel (Cloudflare sets it, so a caller
  can't choose it; this is from memory, since decision 617 does not allow
  reading Cloudflare's docs for it). Exactly one such header holding an
  address (spaces around it ignored). An IPv4 address counts as itself, and
  so does an IPv4 address written as IPv6 (`::ffff:203.0.113.7`). An IPv6
  address counts by its /64 (its first 64 bits), since one IPv6 caller
  usually holds the whole /64 (the conductor's ruling). A missing header, an
  unreadable one or two of them: all such requests share one bucket.
- A failure is a request refused for its key: no key, a wrong key, a
  revoked key or an expired key (the 401). A valid key forgets that
  caller's failures but not its doubling. A scope refusal (403 with a valid
  key) is therefore never a failure.
- 5 failures from one caller within 10 minutes lock it. While locked,
  every request from it, even with the right key, gets 429 before its key
  is looked at: type `rate_limit_error`, code `too_many_wrong_keys`,
  message "Too many wrong API keys from your address: try again in N
  seconds." (N in whole seconds, rounded up, at least 1), with the same
  N in `Retry-After`, no `WWW-Authenticate`, and the S-3.20 headers (already
  added to every answer by `sites::finish`). The request that makes the
  fifth failure is itself still the 401.
- The lock lasts 1 minute the first time and doubles each further time
  (1, 2, 4, 8, 16, 32, then 60 minutes at most). The doubling is forgotten
  after 60 minutes with no failure.
  Proposed decision 1 (approved by the conductor): those 60 minutes count
  from the last failure, or from the end of the last lock when that is
  later. Otherwise a 60-minute lock would always be followed by a 1-minute
  one.
- Held in memory only: at most 10,000 callers, and when full the one
  touched longest ago is dropped. Emptied when the public address stops (an
  apply turning it off, the Gateway's stop) or fails by itself. One warning
  line in gateway.log when a caller is locked, with its address (`/64` for
  IPv6, "an unknown address" for the shared bucket) and the lock's length
  in seconds, and never a key.
- Order through the public listener: the `Host` check (bare 403, never
  counted), then the lock (429), then the key (401, counted), then routes as
  now.

Code (inside the existing `tunnel` and `http` areas, no new area):
- New `crates/gateway/src/tunnel/tries.rs` (+ `tries-tests.rs`): `Caller`
  (read from the headers, the /64 grouping, how it is shown in the log) and
  `Tries`, a `Mutex<HashMap<Caller, Entry>>`. Every method takes `now:
  Instant`, so the tests choose the time and never sleep: `locked(caller,
  now)` gives the time left, `failed(caller, now)` gives the lock's length
  when this failure locks, `succeeded(caller, now)` forgets the failures and
  removes the entry when it has had no lock, and `clear()`. `Tunnel` holds
  one (`tries()`), and `stop()` and `failed()` clear it.
- New `crates/gateway/src/http/public.rs`: `public_host` and `key_only`
  move there from `http.rs` (now 485 lines; a split inside the area), and
  `key_only` gains the lock check, the counting and the warning line.
- `http/error.rs`: `ApiError::too_many_wrong_keys(left)` (429, with
  `Retry-After`).
- `crates/gateway/README.md`: the rule, under the public address.

Tests, named `d620_...` (no spec ID; nothing in the repo yet names tests
after a decision):
- Inside, `tunnel/tries-tests.rs`, on a chosen clock:
  - counting and the 1-minute first lock;
  - failures older than 10 minutes no longer count;
  - doubling 1, 2, 4, 8, 16, 32, 60, 60;
  - the doubling forgotten after 60 quiet minutes;
  - a valid key resets the count but not the doubling;
  - the shared bucket (no header, an unreadable header, a list, a port, two
    headers);
  - IPv6 counted by /64, and IPv4 written as IPv6 counted as IPv4;
  - the 10,000 cap dropping the oldest;
  - `clear()`.
- Inside, through the public listener (`http-public-tests.rs`):
  - the 429 even with the right key, its envelope and headers;
  - another address and the main listener unchanged;
  - a scope refusal not counted (a `read` named key on `POST
    /admin/unload-model`);
  - the shared bucket;
  - stopping forgets every lock.
- Outside, new `crates/gateway-conformance/tests/security/public_tries.rs`,
  with `fake-cloudflared` only (never real `cloudflared`), sending
  `CF-Connecting-IP` straight to the public listener:
  - the lock, even with the right key; other addresses and the main listener
    unchanged; the one log line, with no key in it;
  - a scope refusal not counted, and a valid key resetting the count;
  - the shared bucket and the IPv6 /64;
  - turning off and on again forgets every lock.
- Existing tests that send more than 5 keyless or wrong-key requests through
  the public listener from one bucket get a different `CF-Connecting-IP`
  for each try:
  - inside, `s3_22_s3_2_every_request_needs_the_key_never_trust_or_the_cookie`
    and `s3_22_without_the_key_every_path_and_method_is_refused_first`;
  - outside, `s3_22_without_the_key_every_path_and_method_is_the_401` in
    `security/public_requests.rs`.

Then: run the whole of the security, startup, stopping and config
conformance files and every finishing check. Lift the lock of decision 621
(18.8) only as part of this milestone, once all of this passes.

## Done: the public address locked (milestone 18.8)

What the Gateway now does (feature 27, decision 621): until the wrong-key
slow-down (19.1) is built, nobody can turn the public address on.
- Staging (dry runs, imports and the resource routes included) or applying
  an edit that turns `server.public_tunnel` on is refused for every caller,
  the owner with the sign-in cookie included: 422 `config_write_rejected`,
  one problem at `server.public_tunnel` (E-1.5; `/config/server/public_tunnel`
  for `PUT /admin/config`, `/public_tunnel` for `PATCH
  /admin/settings/server`), "The public address is not available yet: it
  waits for the wrong-key slow-down.", hint "Leave server.public_tunnel off
  for now."; nothing staged or applied. This check comes before S-3.21's
  403 `sign_in_required`.
- A gateway.toml that already says `true` (a hand edit) does not start it,
  at start-up or at any apply: it stays `off`, `GET /admin/config` shows
  that message as its `error`, and gateway.log has one line ("gateway.toml
  turns the public address on, but it was not started: ..."). Keeping it as
  the file says is no turning on, so other edits still stage and apply.
- Turning it off still works (any caller, as before). Nothing is downloaded.
- How tests unlock it: the environment variable
  `RUNVIL_TEST_UNLOCK_PUBLIC_ADDRESS=1`, read only in builds with
  `debug_assertions` (the code reading it is `#[cfg(debug_assertions)]`, so a
  release build has no way to unlock it). The existing public address tests
  set it: outside through `public_address::unlocked()` (`public_address.rs`,
  `public_download.rs`, `public_requests.rs`), inside through
  `Home::stage_by_with` (`tunnel_on-tests.rs`). Lifting the lock in 19.1 is
  deleting `tunnel/locked.rs` and its three callers.

Files: new `crates/gateway/src/tunnel/locked.rs`; `tunnel.rs` (+ tests),
`settings/stage.rs`, `settings/stage/refusals.rs`, `settings/stage/tunnel_on-tests.rs`,
`settings/apply/routes.rs`, `settings/apply/test_home.rs`,
`settings/view/routes.rs` (the route's words; `docs/openapi.json`
regenerated), `crates/gateway/README.md`; outside new
`security/public_locked.rs`, and `security.rs`, `public_address.rs`,
`public_download.rs`. Tests named `d621_...` (no earlier test was named
for an owner decision).

Left: lifting the lock with 19.1.

## Done: Settings > Secrets (milestone 18.9)

What the page now has (feature 35; S-20.23, S-20.21, S-20.29; the owner's
approved sketch, decision 620): a Secrets section in Settings' side list,
after Engines, in a browser and in Workshop's panel.
- One row per connection, the Hugging Face token and the web search key
  (when `[tools.web_search]` is set up): its mark, name, hint (or "Serves
  <models>"), a chip ("Key set", "No key", "Enter again", or "Waiting for
  Apply" once staged from the screen until the bar is clear) and "＋ Add
  key" or "Replace"; "Remove" for a saved Hugging Face token. A key written
  as `${NAME}` shows "From the environment variable <NAME>" in place of the
  buttons; while `HF_TOKEN` decides, "Set by the environment variable
  HF_TOKEN", and, with a saved token too, "A saved token is kept but not
  used while HF_TOKEN is set" with Remove. "＋ Add a key" lists the rows
  without a key. Below, read only, the `.env` file's variables.
- The key box: a text box with its characters masked, autofill and
  spelling help off (decision 483, as on Remote: no password field), made
  once so a redraw never loses or shows it. Save (or Enter) hands the typed
  key straight to the 18.7 service, which stages it (S-20.21: the changes
  bar counts it); blank or `***` is refused at once ("Type or paste the key
  first."), nothing sent. The box is emptied when the answer comes (kept
  only after a 412, as S-20.21 and Remote do), on Cancel and when the
  section closes. A refusal shows under the box, as text.
- The demo for Vinnie (sketches/gateway-demo.html) rebuilt with it, with
  made-up rows (hints only) and staging in memory.

Files: new `web/src/parts/secrets/` (`register.ts`, `draw.ts`, `words.ts`,
`words.test.ts`, `secrets.css`); browser test `web/tests/secrets.spec.ts`
(written, not run by the helper); `web/tests/demo.spec.ts` (Secrets now
built); demo `sketches/demo/data.ts`, `state.ts`, `placeholders.ts`,
`README.md`, `sketches/gateway-demo.html`. `not-yet-built.txt`: S-20.23
removed; S-20.29 no longer names the Secrets key boxes.

Left: Remote's "＋ Add API key" opening Secrets (S-20.14, still listed);
running the browser tests.

## Done: Settings > Security (milestone 18.10)

What the page now has (features 27 and 35; S-3.19, S-3.21, S-3.16, E-1.17,
S-20.25, S-20.29; the owner's approved sketch, decisions 620 and 621): a
Security section in Settings' side list, after Secrets, in a browser and in
Workshop's panel, with three cards.
- Allowed websites: the list in effect; a website the staged edit adds is
  marked "Added, waiting for Apply", one it drops "Removed, waiting for
  Apply" (struck through). Add (or Enter) checks the typed website as the
  Gateway does and shows the Gateway's own words when it is not one,
  sending nothing; a good one, and Remove, are staged (S-2.7) and the
  changes bar counts them. The marks go when the bar is clear.
- Public address: its state (Off, Starting…, Running, Failed) and switch.
  Locked (decision 621): the switch can't turn it on, and the card shows
  the Gateway's reason, "The public address is not available yet: it waits
  for the wrong-key slow-down." If gateway.toml has it on, the card shows
  the Gateway's error instead and the switch turns it off (staged). The
  sketch's warning and Workshop's panel line ("Turn this on from Settings
  opened from the tray.") are in the code for when the lock is lifted, not
  shown while locked. Lifting it in 19.1 is setting `PUBLIC_ADDRESS_LOCKED`
  in `web/src/parts/security/words.ts` to `false`.
- Named keys: the table (name, hint, "Read only" / "Stage changes" / "Full
  control" with the code name as tooltip, created, expires with an
  "Expired" mark, last used; local time). "＋ New key": name (1 to 64
  characters; an empty one is refused, nothing sent), power level and
  expiry (Never, 30 days, 90 days picked first, 1 year); made at once. The
  new key is shown once with Copy and "Copy it now and give it to the
  program. You won't see it again."; Done, or leaving the section,
  forgets it ("＋ New key" waits for Done, as in the sketch). It is held only in the drawing code's closure and the
  one element showing it: never in the screen's state, the browser's
  storage, an address or the console. Revoke asks first, in red, and
  revokes at once.
- The demo for Vinnie (sketches/gateway-demo.html) rebuilt with it: one
  made-up website, two made-up keys (hints only), the public address
  locked; a key made in the demo is plainly fake (`rvgw-demo-NOT-A-REAL-KEY`).
  The demo's `PUT /admin/config` now reads the body's `config` as the
  Gateway does (it kept the whole body before).

Files: new `web/src/parts/security/` (`register.ts`, `draw.ts`, `words.ts`,
`words.test.ts`, `security.css`); browser test `web/tests/security.spec.ts`
(written, not run by the helper); `web/tests/demo.spec.ts` (Security now
built), `caches.spec.ts` and `llama-cpp.spec.ts` (Security in the side
list); demo `sketches/demo/data.ts`, `state.ts`, `placeholders.ts`,
`README.md`, `sketches/gateway-demo.html`. `not-yet-built.txt` unchanged
(S-20.25 is Settings > Gateway).

Left: running the browser tests; lifting the lock with 19.1.

## The owner's answer of 2026-11-28 (early morning): decision 622

The Settings side-list item planned as "Gateway" (S-20.25, sprint 20) is
named **General**: the whole app is the Gateway, so a "Gateway" item inside
it is confusing. It holds the `[server]`, `[timeouts]`, `[local]`,
`[downloads]`, `[hf]` and `[ui]` settings, home-network access, trust and
the Stop button. SPEC-QUESTIONS row 63 for the spec side.

Fixes after the 18.10 browser run and review:
- The Security service read the public address's `error` only while
  `failed`; the Gateway gives the lock's reason while `off` (18.8), so a
  gateway.toml that turns it on now shows that reason on the card.
- The lock is now in the service too: `PUBLIC_ADDRESS_LOCKED` and the
  Gateway's words live in `web/src/services/security.ts`, and turning the
  public address on is refused there with those words, nothing sent
  (browser and panel alike); turning it off is unchanged.
- The demo's planned "Gateway" Settings item is now "General" (decision
  622), at `#/settings/general`.

## Done: the wrong-key slow-down and the lock lifted (milestone 19.1)

What the Gateway now does (feature 27; the owner's decisions 620 and 621,
built as "Plan kept for sprint 19" says, with its proposed decision 1):
- Through the public address only, a caller (the address in
  `CF-Connecting-IP`; IPv6 by its /64, IPv4 written as IPv6 as IPv4; no
  readable header: one shared bucket) that gets 5 refusals for its key
  (the 401) within 10 minutes is locked: every request from it, even with
  the right key, gets 429 `rate_limit_error` `too_many_wrong_keys`, "Too
  many wrong API keys from your address: try again in N seconds.", with N
  in `Retry-After`, no `WWW-Authenticate`, and the security headers. Order:
  the `Host` check, the lock, the key, then routes as before. A valid key
  forgets the caller's failures (so a scope refusal never counts) but not
  its doubling. Locks last 1, 2, 4, 8, 16, 32, then 60 minutes; the doubling
  is forgotten after 60 quiet minutes (from the last failure or the end of
  the last lock, whichever is later). In memory only, at most 10,000
  callers (the one touched longest ago goes), emptied when the public
  address stops or fails. One warning line per lock in gateway.log with
  the address and the lock's length, never a key. The main and
  home-network listeners are unchanged.
- The 18.8 lock is gone: the public address is turned on again exactly as
  18.5 and 18.6 built it (only the Settings page with its sign-in cookie,
  or a hand edit of gateway.toml; a key turns it off). `tunnel/locked.rs`,
  its callers and `RUNVIL_TEST_UNLOCK_PUBLIC_ADDRESS` are removed.
- The page: `PUBLIC_ADDRESS_LOCKED`, `LOCKED_REASON` and the service's
  "locked" refusal are removed. In a browser the Security card's switch
  turns the public address on (staged, with the sketch's warning); in
  Workshop's panel it can't, and S-20.25's line "Turn this on from
  Settings opened from the tray." is shown again.

Files: new `tunnel/tries.rs` (+ `tries-tests.rs`) and `http/public.rs`
(`public_host` and `key_only` moved out of `http.rs`, a split inside the
area); `tunnel.rs` (+ tests), `http.rs`, `http/error.rs` (+ tests),
`http-public-tests.rs`, `settings/stage.rs`, `settings/stage/refusals.rs`,
`settings/stage/tunnel_on-tests.rs`, `settings/apply/routes.rs`,
`settings/apply/test_home.rs`, `settings/view/routes.rs` (`docs/openapi.json`
regenerated), `crates/gateway/README.md`; deleted `tunnel/locked.rs`.
Outside: new `security/public_tries.rs` and `security/public_turn_on.rs`
(replacing the deleted `security/public_locked.rs`), `security.rs`,
`public_address.rs`, `public_download.rs`, `public_requests.rs` (a
different `CF-Connecting-IP` per refused try). Page: `services/security.ts`
(+ test), `parts/security/` (`words.ts`, `words.test.ts`, `draw.ts`,
`register.ts`, `security.css`), `web/dist` rebuilt; browser tests
`web/tests/security.spec.ts` and `demo.spec.ts` updated (not run).
`not-yet-built.txt`: S-20.25's note no longer says "shown locked". Tests
named `d620_...` (no spec ID).

Left: running the browser tests; rebuilding the demo for Vinnie
(`sketches/demo`, whose public address card now has a live switch).

## Done: the llama.cpp download tightened (milestone 19.2)

What the Gateway now does (feature 4/23; the owner's decision 620, item 3),
as the `cloudflared` download already did (18.6):
- `RUNVIL_GITHUB_API_URL` is used only when it is an address on this
  computer (`127.0.0.1`, `localhost`, `[::1]`). Any other address stops the
  llama.cpp side asking GitHub in a test build (an error naming the
  variable), and in a release build is not used: GitHub itself is, with one
  warning line in gateway.log. Not set or blank: GitHub itself, as before.
- Every request to GitHub (the release list, a release, the notes, the
  build files) follows at most 5 redirects, and only to https on
  `github.com`, `objects.githubusercontent.com`,
  `release-assets.githubusercontent.com` or `api.github.com` (an address on
  this computer only when the API is a stand-in there).
- A release whose build file (or NVIDIA libraries file) is listed anywhere
  but https on GitHub's three file hosts is refused before anything is
  downloaded: "release <tag> lists <file> at <address>, which is not one of
  GitHub's addresses". The checksum check is unchanged.
- The code copies `tunnel/download.rs`'s pattern into the llama area
  (`llama/github/trust.rs`); sharing it would have moved code between areas.

Files: new `crates/gateway/src/llama/github/trust.rs` (+ `trust-tests.rs`);
`llama/github.rs`, `llama/install.rs`, `crates/gateway/README.md`. Outside:
three tests in `crates/gateway-conformance/tests/llama/more.rs` (a file
listed off GitHub, a redirect away, a redirect loop). Tests named
`s13_3_d620_...` and `s13_8_d620_...`. `not-yet-built.txt` unchanged.

Note: `tunnel/download.rs` stops redirects at `previous().len() >= 5`, and
reqwest counts the first address in `previous()`, so `cloudflared`'s download
actually follows at most 4 redirects. Left as it is (the conductor's call);
the llama.cpp side follows 5.
