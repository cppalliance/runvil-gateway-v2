# Sprint 17 builds (day of 2026-11-27): visible screens

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.
- **17.1, Try it (API page, item 7b): send reading requests from the API page.**
  Open a route on the API page (or /docs) and press Try it: reading routes send for real and show the answer, status, type, size and time;
  changing routes show a greyed button for now, and routes that stop the Gateway, take a key, never end or return a file explain why there is none.
- **17.2, Try it (item 7b): changing requests, with "Are you sure?".**
  Routes that change something now have an orange Try it with a body box (keys shown only as "***"), a dry-run tick and "Are you sure?" before anything is sent;
  Apply, unload, clearing caches and removing model files ask in red, and a key typed into a body is refused before it can leave the page.
- **17.3, Try it (item 7b): chats, web search and other requests that change no settings.**
  These now have an orange Try it with a lighter "Are you sure?" (an online model or Brave may charge); chats are sent whole and wait up to 5 minutes.
  Try it is now complete on the API page and /docs.
- **17.4, feature 28 (Logs) part a: reading, following and exporting the logs, behind the scenes.**
  The Gateway can now list its logs and the model servers' logs, read and follow them, and export them all as one ZIP, only for the page's sign-in on this computer;
  keys and the sign-in are hidden in every line, and model server logs now hide keys as they are written. The Logs screen comes in 17.6.
- **17.5, feature 28 (Logs) part b: the request monitor, behind the scenes.**
  The Gateway now keeps the last 50 chats (and any running ones) in memory with their prompt, reply, tokens and speed, for the page's sign-in only, with keys hidden;
  turning `request_monitor` off stops it. The Requests tab that shows them comes in 17.7.
- **17.6, feature 28 (Logs) part c: the Logs screen, and speed lines.**
  Logs is now in the left menu: pick the Gateway's log or a model's log, read it with errors in red, Follow it live, or Export all logs as one ZIP (keys show as "redacted");
  every 10 seconds the Gateway's log also gets each loaded model's speed (`stats_interval_seconds`, 0 = off). The Requests tab comes in 17.7.
- **17.7, feature 28 (Logs) part d: the Requests tab, and "Open its log" links.**
  Logs now has a Requests tab listing recent chats (first line of the prompt, model, time, tokens, speed); click one to see its prompt, reply and numbers. "Clear finished" asks first.
  A model that failed to load now has "Open its log" on Local and in its red notice, which opens that model's log with the problem lines in red. Feature 28 is done.
- **17.8, Profiles as its own menu item (item 7d).**
  The left menu is now Local, Remote, Profiles, Logs, API, Settings. Profiles lists your profiles with their models, Activate switches, New and Edit stage changes for Apply,
  and Remove asks first; a profile waiting for Apply has Activate greyed. Fixes old bugs #27 (heading twice), #28 ("0 models") and #30 (new profile became "No profile").
- **17.9, the demo for Vinnie (no feature): sketches/gateway-demo.html.**
  One file that runs the real page with made-up data, no Gateway needed: double-click it to open it in a browser. Every built screen works, Try it included;
  Gateway, Secrets and Security under Settings say "Not built yet". Rebuild it with `node sketches/demo/build.ts` (sketches/demo/README.md).

## Sprint 17 checkpoint: how to try what's new

1. Run SWAP-IN-NEW-GATEWAY.cmd (go back any time with SWITCH-BACK-GATEWAY.cmd), then open Settings from the Gateway's tray icon.
2. **Profiles** (left menu): see your profiles and their models; press Edit, tick a model, Save, then Apply in the orange bar; press Activate on another profile.
3. **Logs**: pick the Gateway's log or a model's log; tick Follow and load a model on Local to watch lines arrive; press Export logs for a ZIP.
4. **Logs > Requests**: send a chat from Workshop, then click its row to see the prompt, reply, tokens and speed.
5. **API**: open `GET /v1/models`, press Try it, then Send. Open `POST /admin/config-apply` to see the red "Are you sure?" (press Cancel).
6. The demo: double-click sketches\gateway-demo.html in the gateway-v2 folder; nothing needs to be running.
- **Sprint 17 follow-up: typing in Try it is never lost.**
  If the API page refreshed Try it while you typed in a box (it reads the settings revision as it opens), your typing could go nowhere; now the box keeps your place. Found by a test that failed once.
