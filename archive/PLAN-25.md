# Plan for feature 25: Hugging Face token, gated and private models

Sprint 14, milestones 14.7 to 14.11 (accepted by the conductor,
2026-11-23). Behind the scenes only: no page changes (the token's row
comes with Secrets, feature 35; the "Gated" and "Private" badges with 36;
`sketches/MISSING-FROM-MOCK.md`).

## In short (for the owner)

The Gateway gets a route to save, replace and clear your Hugging Face
token. Like any setting, the change is staged first, then applied. The
token is saved encrypted and only ever shown as `***`. It also gets a
check that Hugging Face accepts a token, a relay for browsing a mirror or
gated repos, and a fallback: when Hugging Face refuses a token that has
expired, public models still download, without it.

## Already built (no work)

S-17.4 and S-17.5 for search, model pages, versions and downloads. S-3.8
for the download routes and the load route's cookie/key rule. The staging
engine's 422 `set_by_environment` refusal. `[hf] token` saved encrypted
(feature 26).

## The parts, in build order

### 25a (milestone 14.7): the token route, and the token live after apply
- `GET`, `PUT`, `DELETE /admin/hf/token` (S-17.8), staged through 37a's
  shared staging write: revision (E-1.1, E-1.2), dry run (E-1.4),
  refusals pointing into the body (E-1.5), who staged it (E-1.15) and the
  change log (E-1.19). `GET` reads the `hf.token` entry (status, hint,
  source; `source: null` when there is none) plus the saved key's own
  status (S-2.12, S-2.14), with the revision.
- The Gateway's own token becomes one shared value that can be swapped
  while running. The Hugging Face routes, the download routes and the
  loads all read it. It is recomputed at apply (the file, then
  `HF_TOKEN`, then the saved token) and hidden from the log. `hf.token`
  no longer waits for the next start (S-2.25: "next request").
- IDs: S-17.8, S-2.25, S-2.12 (route part), S-2.13 (this key).

### 25b (milestone 14.8): the token check
- `POST /admin/hf/token/validate` (S-17.9), with its memory and limits
  (S-17.10). Includes a test from runvil-gateway#25 (a made-up token is
  `invalid`). File: `hf/validate.rs`.

### 25c (milestone 14.9): the relay
- `GET` and `HEAD /admin/hf/relay/{tag}/{path}` (S-17.11, S-17.12,
  S-17.15), with S-4.15's tag (HMAC, random key per start), tested inside
  the code. `/health` stays exactly `{"status":"ok"}` (DECISIONS.md
  D-107). File: `hf/relay.rs`.

### 25d (milestone 14.10): a refused token read again without it
- S-17.6, S-17.7 and S-18.14 in file lists, downloads (load and download
  routes) and the version list, plus the load's notice and
  `hf_token_rejected`. Files: `download/hub.rs`, `fetch.rs`, `list.rs`,
  `hf/versions.rs`.

### 25e (milestone 14.11): the load route's own token header
- S-10.30, the load part of S-18.13, and S-18.4's advice text.

## Left for later (not-yet-built lines kept)
- S-17.30 and `/health`'s `hf_relay`: feature 14 builds `/health`'s full
  body (D-107 wins).
- S-17.34: in this build, a load with a copy on the computer never asks
  Hugging Face, so the notice has nothing to say yet.
- S-9.18 waits for feature 10, S-10.25 for 11 and S-18.31 for 23.

## Decisions (accepted by the conductor)
- `GET /admin/hf/token` gives `source: null` when there is no token.
- S-17.34 stays not built (see above).

## Done: 25a (milestone 14.7)

**What the Gateway now does.** `GET /admin/hf/token` says whether a
Hugging Face token is in use, where it comes from (`file`, `environment`,
`stored` or null), the saved token's own status and the revision (with
`ETag`), never the token itself. `PUT` stages a new token (spaces and
quotes trimmed, 1 to 512 characters). `DELETE` stages its removal. Both
go through the same staging write as every settings route: the revision,
dry runs, every check, refusals pointing at `/token`, who staged it and
the change log. While `HF_TOKEN` decides, `PUT` is 422
`set_by_environment`. A `${NAME}` reference is refused, since references
are written only by hand. After the apply, the new token (encrypted in
the store, hidden from the log) is used from the next request to Hugging
Face by the Hugging Face routes, the download routes and the loads,
without a restart. `hf.token` now shows `applies: next_request`, and its
apply answers `reloaded`, not `restart_required`.

**Files.** New in the `hf` area: `hf/own_token.rs` (the shared token),
`hf/token.rs` and `hf/token/routes.rs` (the route, split so the routes
sit in a routes.rs), and tests and examples. Changed: `hf.rs`,
`llama/loads.rs`, `llama/loads/files.rs`, `startup.rs`,
`startup/services.rs`, `settings/live.rs`, `settings/apply/effects.rs`,
`settings/apply/routes.rs`, the docs and the page's generated types, and
`not-yet-built.txt` (S-17.8 and S-2.25 done; S-2.12, S-2.13 and S-2.14
narrowed). Conformance: new `tests/hf/token_route.rs`, plus the route
added to the cross-site lists.

**Left.** 25b to 25e as planned. The token's row on the page comes with
feature 35.

### Review fixes (14.7)
1. Start-up model downloads now read the token for each model, so a
   model still waiting its turn uses a token applied meanwhile
   (`download.rs`, `startup.rs`, `startup/services.rs`).
2. While `HF_TOKEN` decides, any `PUT /admin/hf/token`, even of `"***"`,
   is 422 `set_by_environment` and stages nothing, whether or not a token
   is saved. The check reads `gateway.toml` as it is on disk.
   `settings/stage/refusals` is now visible inside the crate for this.
3. The token in `PUT`'s body is marked `writeOnly` in the OpenAPI
   document, and the docs were regenerated.
4. New tests: a load and `POST /admin/downloads` use the applied token
   for the cookie (`tests/download/hf_token.rs`), and the order after an
   apply is file, then `HF_TOKEN`, then saved (`effects::own_hf_token`,
   inside, plus file then `HF_TOKEN` from outside).

## Done: 25b (milestone 14.8)

**What the Gateway now does.** `POST /admin/hf/token/validate` says
whether Hugging Face accepts a token: the caller's `X-Runvil-HF-Token`,
else, for the owner's page, the Gateway's own token, else none
(`missing`, nothing asked). It asks `<[hf] base_url>/api/whoami-v2`
with the token, following redirects as S-17.4 says (the token never
goes past Hugging Face's own address), within 10 seconds, and answers
`valid` (2xx), `invalid` (401), `rate_limited` (429, with
`retry_after_seconds` from `Retry-After`) or `unavailable` (anything
else, no answer in time, no connection). It remembers answers in memory
only, by the token's SHA-256 and the address (`valid` and `invalid` an
hour, others 15 seconds or `Retry-After`, at most 4,096). Each caller
address may reach Hugging Face 3 times an hour (at most 4,096
addresses). A second request for a token already being checked waits
up to 30 seconds for that check's answer. This computer only, with the
key or the cookie; the cross-site check covers it. It takes no body.
The token, and its hash, never reach an answer or the log.

**Decisions (accepted by the conductor).** `Retry-After` counts only
as whole seconds (a date counts as none); every check sent counts
toward the caller's 3, even one with no answer, while a kept answer or
waiting for another's check uses none; the caller is the peer's
address, its port aside; a body sent is ignored.

**Files.** New: `hf/validate.rs`, `hf/validate/routes.rs`,
`hf/validate/memory.rs` (split so each stays small), their tests, and
`hf/examples/check_hf_token.json`. Changed: `hf.rs`, `http-tests.rs`,
the docs and the page's generated types, `not-yet-built.txt` (S-17.9
and S-17.10 done; S-17.4 and S-17.5 narrowed to the relay and S-9.18).
Fake Hugging Face: `GET /api/whoami-v2`, its `tokens` and its
`whoami_wait_for` hold. Conformance: new `tests/hf/token_check.rs`
(with the test from runvil-gateway#25), and the route added to the
list of routes that change something (cross-site checks).

**Left.** 25c to 25e as planned. The check's button on the page comes
with feature 35.

### Review fixes (14.8)
1. Every loopback address (all of `127.0.0.0/8`, `::1`, and IPv4
   loopback written as IPv6) counts as one caller, so other loopback
   addresses can't get around the 3-an-hour limit or fill the table.
   Answers stay remembered by the token's hash and the Hugging Face
   address, as S-17.10 says.
2. Only checks that reach Hugging Face count: a check with no connection
   or no answer in 10 seconds is given back to its caller (the spec wins
   over decision 423's wording).
3. A remembered `rate_limited` gives the seconds still to wait (rounded
   up, at least 1 while it is remembered), not Hugging Face's first
   figure.
4. Stronger tests: the hiding test runs a real check first, then looks
   for the token and its hash (hex, either case, and as bytes) in what
   `Debug` shows. The 10-second limit and the waiting are now proven
   from outside, with the fake holding the check: both requests answer
   `unavailable` after 10 to 30 seconds, from one check.
5. New inside test: a `Retry-After` of 60 is remembered past 15
   seconds and counts down, then Hugging Face is asked again. The
   checks now read the time through a clock that tests can move.

## Done: 25c (milestone 14.9)

**What the Gateway now does.** `GET` and `HEAD
/admin/hf/relay/{tag}/{path}` fetch `<path>?<query>` from the Hugging
Face address in use (`[hf] base_url`) and stream the answer back, any
status included, marked `X-Runvil-HF-Upstream: 1` (S-17.11, S-17.12). The
tag is the first 12 hex digits of an HMAC of the address, keyed with 32
random bytes chosen at each start (S-4.15). Checks, in order: a tag that
is not current is 409 `hf_address_changed`; a path part that is `.`, `..`
or holds a `\` (also when percent-encoded) is 400 `Invalid path.`; then
the token header (S-17.5's 400). Nothing refused is sent. Only `Accept`
(else `*/*`), `User-Agent` and the token of S-17.5 are sent, the token
only where S-17.4 allows (not past a redirect off the address); the
caller's body and other headers never are. Only S-17.12's ten headers
come back, `Link` rewritten through the relay; cookies and every other
header are dropped. No answer: 502 `upstream_connect` with its kind. This
computer only, with the key or the cookie; the cross-site check covers
it. `/health` still answers exactly `{"status":"ok"}` (D-107), so nothing
uses the relay yet.

**Decisions (accepted by the conductor).** The tag is taken of
`[hf] base_url` without a trailing `/`, matched exactly; relayed answers
also carry `nosniff`, `Content-Security-Policy: sandbox; default-src
'none'`, `X-Frame-Options: DENY` and `Referrer-Policy: no-referrer`, so
nothing relayed runs on the Gateway's address (Hugging Face's own
`Cache-Control` is kept, as S-17.12 says); 10 seconds to connect, 30
seconds for each read and 30 seconds for the whole answer (as the search
and model routes), one piece in memory at a time, an answer still coming
then cut off; every `<url>` in every `Link` value is rewritten, and with
no `Host` there is no `Link`; an address built outside the Hugging Face
address is refused as `Invalid path.`.

**Files.** New: `hf/relay.rs`, `hf/relay/routes.rs`, their tests
(`hf/relay-tests.rs`, `hf/relay/routes-tests.rs`,
`hf/relay/answers-tests.rs`, split to stay under 500 lines) and
`hf/examples/relay_hugging_face.json`. Changed: `hf.rs`,
`download/hub.rs` (a send with any method and S-17.11's error kinds),
`http-tests.rs`, the docs and the page's generated types,
`not-yet-built.txt` (S-17.11 and S-17.12 done, S-17.4 done; S-17.5 and
S-17.15 narrowed; S-4.15 partly built: the tag). Conformance: new
`tests/hf/relay.rs`, the relay added to the cross-site list, and the
access test's helper now reads a `HEAD` answer without a body.

**Left.** 25d and 25e as planned. `/health`'s `hf_relay` and S-17.30
come with feature 14.

### Review fixes (14.9)
1. A task of its own now reads Hugging Face's answer, one piece ahead of
   the caller, and stops at the 30-second limit (decision 426) whether or
   not the caller reads: Hugging Face's connection is closed then, and
   the caller's answer ends in an error, never as a whole one.
2. A `Link` part whose address cannot be read is dropped; the value is
   split into parts at commas outside `<...>` and quotes.
3. `Link` uses the request's `Host` only when it is a plain `host[:port]`
   (letters, digits, `-`, `.`, or `[IPv6]`, with a port of digits);
   otherwise `Link` is left out.
4. New tests by behaviour: the connect limit (on Windows a closed port
   answers only after about 2 seconds), a `HEAD` answer's headers, an
   address built outside the Hugging Face address refused, and the real
   limits (10 s, 30 s, 30 s) asserted on `Relay::new`. The tests that
   need nothing listening use the discard port, so another test's
   stand-in can never take that port.
5. The document's 200 answer is any content type (`*/*`); docs and the
   page's types regenerated.

Seen failing first: `s17_11_s17_12_a_caller_that_reads_nothing_is_cut_off_at_the_whole_limit`,
`s17_12_a_link_part_whose_address_cannot_be_read_is_dropped`,
`s17_12_only_a_plain_host_is_used_in_links`,
`s17_12_a_host_that_is_not_a_plain_host_gives_no_link`,
`s17_12_the_document_says_the_answer_may_be_any_content_type`. Passed at
once, the behaviour being already right: the limits, connect-limit,
`HEAD` headers and outside-address tests.

## Done: 25d (milestone 14.10)

**What the Gateway now does.** When Hugging Face answers 401 to a read
that carried the token (an expired or revoked one), the read is sent once
more at once without `Authorization`, same range, with the same limits (15
seconds to connect and 60 for each read; nothing whole to share). This
happens in a load of `org/repo:QUANT` (its file list and each file), a
download from the download routes and a version list. Each has its own
record, forgotten when it ends. An answer below 400, or a 404
`EntryNotFound`, is used and noted "read without the token" (with S-17.6's
warning, except for `EntryNotFound`). Anything else uses the first 401 and
notes "failed too", with the info line naming `HTTP <status>`, `timeout`,
`connection error` or `request error`. After "read without": a load or a
version list reads without the token first and sends a read again with it
only after a 401 (a 401 then notes "failed too", decision 428). A download
never sends the token again and logs once that it downloads without it.
Other statuses, reads with no token, and the relay, token check, search,
model pages and pinned links are sent once. A load that read without the
token ends its `memory_warning` with S-17.7's notice (load route answer and
library row) until its next load. A load that failed too answers 400
`hf_token_rejected`, logs `Load of <repo>:<quant> failed: Hugging Face
rejected the token`, and downloads nothing. A download's row shows nothing
more. No line or answer names the token.

**Decisions (accepted by the conductor).** A 401 counts only when the
request that got it carried the token (a 401 from past a redirect off the
Hugging Face address is not read again). A download's "downloading without
it" line is logged when it first reads without the token.

**Files.** New: `download/hub/refused.rs` and its tests (split out of
`hub.rs` to stay small), conformance `tests/download/hf_refused.rs`.
Changed: `download/hub.rs`, `download.rs`, `downloads/run.rs`,
`hf/routes.rs`, `llama/load.rs`, `llama/loads.rs`, `llama/loads/files.rs`,
`llama/loads/routes.rs` (doc), `llama/models.rs`, `llama/models/usage.rs`
and its tests, `docs/openapi.json`, `not-yet-built.txt` (S-17.6, S-17.7,
S-18.14 partly built; S-17.3, S-17.17, S-18.4, S-18.15 narrowed). Fake
Hugging Face: `refused_tokens` (401 `Invalid credentials in Authorization
header` for those tokens), with a test.

**Left.** S-9.18's repo question, the Xet check (S-18.10), `/admin/status`
(S-10.25), the fallback to the files on the computer (S-18.7) and downloads
started by a request (S-18.31, S-18.32) come with their features. 25e as
planned.

### Review fixes (14.10)
1. In a download, once Hugging Face has refused the token, no later read
   sends it again, even after "failed too" (S-18.14).
2. New tests by their exact log text: S-17.6's info line for each kind
   (`HTTP 403`, `timeout`, `connection error`, `request error`), and no
   warning for a 404 `EntryNotFound`.
3. New test: after "read without", a read that gets 401 without the token
   and 200 with it uses the 200, and the record stays "read without".
4. The token-hiding test now runs real refused reads in a load and a
   download and checks both the log and `Debug` (`hub/refused-logs-tests.rs`,
   a new file beside `refused-tests.rs`).

Seen failing first: `s18_14_a_download_never_sends_the_token_again_after_failing_too`
(the code was wrong); the seven others failed against a deliberate break,
then passed once it was undone.

## Done: 25e (milestone 14.11)

**What the Gateway now does.** `POST /admin/load-model` reads the caller's
`X-Runvil-HF-Token` header (surrounding spaces removed; empty counts as not
sent). When the load must download its files, that token is used for the
download in place of the Gateway's own (the sign-in cookie) or none (the
key) (S-10.30, S-18.13). A load whose files are already on the computer asks
Hugging Face nothing and ignores the header. A header that is not text or
is over 512 characters is S-17.5's 400, checked before the body and before
anything starts, also for a model already on the computer. The header is
never saved, logged or answered, and goes only to Hugging Face's own address
(never past a redirect off it, S-17.4). A refused caller's token goes
through S-17.6 and S-17.7 like the Gateway's own, with the spec's words
unchanged. A refusal of access (401 or 403) in a download made with a
caller's own token, on the load route or the download routes, ends with
S-18.4's advice: `... accept its license on huggingface.co and send a
Hugging Face access token in the X-Runvil-HF-Token header.` Time limits are
unchanged. The load route's document lists the header (write-only).

**Decisions (accepted by the conductor).** 1. A bad header is a 400 even
when the files are on the computer. 2. The advice applies to the download
routes as far as S-18.4's wording covers them, ending with a full stop. 3.
S-17.6 and S-17.7 apply to a caller's token with the spec's wording. 4.
`POST /models/load` (S-4.13) is not built, so S-10.30 stays partly built.

**Files.** `hf.rs` (`Whose`: whose token a request uses, its `Debug` hiding
the token; `Hf::token` now uses it), `download/list.rs` (`Advice`),
`download/hub.rs` (a hub's advice), `download/fetch.rs`, `download.rs`
(`Place.advice`), `downloads.rs`, `downloads/run.rs` (`Work::hub`, split out
to keep `fetch_all` under clippy's length), `downloads/routes.rs`,
`llama/loads.rs`, `llama/loads/files.rs`, `llama/loads/routes.rs`,
`llama/loads/restart.rs`, `hf/routes.rs`, `startup/services.rs`, tests
(`hf-tests.rs`, `download-tests.rs`, `downloads-tests.rs`, `docs-tests.rs`,
`llama/loads/gate.rs`, `llama/loads/hold.rs`), `docs/openapi.json`,
`not-yet-built.txt` (S-18.4 done; S-3.8, S-10.30, S-18.13 narrowed).
Conformance: new `tests/download/load_token.rs`.

**Left.** `POST /models/load` (S-4.13), downloads started by a request and
their header (S-18.31), S-9.18's question. Feature 25 is otherwise done.

### Review fixes (14.11)
1. The "files on the computer ignore the header" check now unloads the
   model first, so the load really starts it from its files and asks
   Hugging Face nothing.
2. New test: a file download refused (403) after the list was read ends
   with S-18.4's header advice (`load_token.rs`, a fake rule refusing the
   file).
3. `not-yet-built.txt`: S-3.8 still lists `GET /admin/download-progress`
   (S-18.26); S-18.13 still lists loads started by a request (S-10.2) and
   the default embedding model.
4. `Place` now has a `Debug` that hides the token, with a test.

Seen failing first: `s3_15_a_place_never_shows_its_token` (the code was
wrong); fixes 1 and 2 failed against deliberate breaks (a load downloading
a model already on the computer; a refused file giving S-17.3's advice),
then passed once they were undone.
