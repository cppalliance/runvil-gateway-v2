# The owner's sprint 10 answers (OVERNIGHT-DECISIONS.md 161 to 163)

The owner's answers of 2026-11-21, evening, built in sprint 13. They belong
to feature 3 ("Open questions and small fixes"). They touch Discover's
model card, loading and the libraries of R-7. 164 waits for feature 36.

## Done: the owner's sprint 10 answers (milestone 13.7)

- **161, card anchors.** A `#name` link in a model card now scrolls to
  that heading inside the card. The page's address stays the same, so the
  screen no longer jumps to Local. Headings get names the way GitHub names
  them (lower case, punctuation dropped, spaces as `-`, repeats `-1`,
  `-2`). The names are kept in the page's code and never written into the
  card. A link to a name with no heading does nothing.
  Files: `web/src/core/card-anchors.ts` (new),
  `web/src/core/card.ts`, `web/src/screens/discover/draw-card.ts`,
  `web/dist/app.js`. Tests: `web/src/core/card-anchors.test.ts` (new, 3),
  and a click check in `web/tests/card.spec.ts` (browser run left to the
  push).
- **162, unreadable header.** A model found on disk whose file header
  cannot be read (or gives no limit) loads with 32,768 tokens, as S-11.4
  says, with no note. `GET /admin/model-info` shows the same. Files:
  `crates/gateway/src/library/target.rs`, `library.rs`. Tests: a new inside
  test, `s11_4_a_found_model_whose_header_cannot_be_read_loads_with_32768_tokens`.
  The changed checks are in `library-tests.rs`, conformance `library.rs`
  and `downloads/loads.rs`. The S-11.4 line in `not-yet-built.txt` is
  shortened.
- **163, no proxy for this computer.** In a release build, a request to
  `localhost` or a loopback address now always goes direct, for example a
  local mirror in `[hf] base_url`. Every other request still follows the
  environment's or Windows' proxy settings, with the proxy's user and
  password kept. The rule is checked for each request, redirects included.
  Test builds still use no proxy (decision 143). Files:
  `crates/gateway/src/llama/github/proxy.rs` (new),
  `llama/github.rs`, `download/hub.rs` (`on_loopback` now also counts an
  IPv4 loopback address written as IPv6). Libraries: `base64` 0.23.1 (MIT
  OR Apache-2.0), already in the tree, made direct. hyper-util's
  `client-proxy` and `client-proxy-system` features are now named; reqwest
  already turned them on. Tests: `llama/github/proxy-tests.rs` (new, 4).
  They use stand-in proxy settings and a stand-in proxy listener, and never
  read the computer's settings. `LATER.md`'s proxy item is marked built.
- **Review fixes (13.7):** a proxy user or password holding `%` is now
  sent as the settings give it (`p%2541ss` means `p%41ss`). `localhost.`
  and any name ending `.localhost` also go direct, as the page's rule does
  (one rule, `download::hub::on_loopback`). A name that only looks up to a
  loopback address still uses the proxy (LATER.md). New tests: 1, plus more
  cases in the loopback test.
- **Known effects:**
  - A header read that times out (60 seconds at a load) counts as a header
    that cannot be read: the model loads with 32,768 tokens (decision 162's
    wording).
  - Middle-clicking a card's `#name` link, or opening it in a new tab,
    opens the page at `#name`, which S-20.7 sends to the Local screen.
  - When picture links (S-14.17 to S-14.19) are built, they need their own
    proxy reading by the spec's rules there; this rule is only for the
    GitHub and Hugging Face clients.
- **Left:** the browser test's new click check runs at the next push.
