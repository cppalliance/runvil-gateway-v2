# Plan 24.20: Settings > Gateway and the Stop button (feature 35, S-20.25's Gateway part, S-20.28)

From the owner's approved sketch `sketches/stop-button.html` (2026-12-03, as recommended): tab "Gateway"
(second, after System), Stop in its own box at the bottom, an in-page "Stop the Gateway?" question,
a red notice on a refusal, the box absent in Workshop's panel.

## Done: 24.20
- `POST /shutdown` accepts the page's cookie (route access ThisComputerKeyOrCookie), so no Rust change.
- `core/api.ts`: one narrow `stopGateway()` (browser only, exactly `POST /shutdown`); `send()` and Try it still refuse it; after a 2xx the page asks for nothing more.
- `parts/gateway/` (read, words, controller, draw, register, css): the plain settings of [server], [timeouts], [local], [downloads], [hf], [ui] (changeable ones are boxes staged through the existing stager; others read only with the reason), then the Stop box.
- Left out: settings that carry a report (cache place, home-network, public address, scan folders), secrets, list values (their own screens); friendly names (rows show the key); the rail going grey after a stop (the side list hides).
- Browser tests written, not run: `web/tests/gateway-stop.spec.ts`; section lists updated in `caches.spec.ts`, `llama-cpp.spec.ts`, `secrets.spec.ts`.
- not-yet-built.txt: S-20.28 and S-1.26 removed; S-20.2 and S-20.25 reworded.

## Done: 24.21

Owner's report (2026-12-04): after a failed load of Qwen3-4B and a good second load, the red notice at the top stayed. Checked the spec (S-20.6, S-20.11), decision 538 and the approved sketches (logs.html, gateway-demo.html): none says a later successful load clears an error notice; S-20.6 gives errors a red notice and the screen stays as it was. Notices go only by the close X (`dismiss`), or the changes bar's `clearNotices`. No code changed. A clear-on-success rule would be a new design choice: put it on the later list or ask the owner.

**Update (owner's decision, 2026-12-04, beyond the spec):** a successful load of a model clears that model's own failed-load notice only; other notices stay until closed. Built test-first: `clearLoadFailures` in core/notices.ts (notices carry `model`), called from services/loads.ts on a good answer or a progress `ready`. Unit tests: notices.test.ts, loads.test.ts (seen failing first). Browser test added in web/tests/local.spec.ts (not run). SPEC-QUESTIONS row 90 asks the spec side to add it to S-20.6. Not committed.
