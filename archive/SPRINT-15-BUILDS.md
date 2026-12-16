# Sprint 15 builds (day of 2026-11-24)

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.
- **15.2, feature 29a part a: chats with OpenAI-style online models, set up in the settings file.**
  A connection and its models added to gateway.toml in Notepad (PLAN-29a-1.md, "How you try it")
  appear in Workshop's model list and answer chats; your provider key goes only to that provider and is
  never shown or logged. Nothing new on the page.
- **15.3, feature 29a part b: the Runvil cloud model sheet.**
  The Gateway keeps the cloud model sheet (the list of online providers and their models) in
  cloud-provider-models.json in your .runvil folder and downloads it again in the background when it is
  over a week old; the Remote page (34a) will use it. Nothing new on the page.
- **15.4, feature 29a part c: connecting and disconnecting online providers through the Gateway's routes.**
  A program (and later the Remote page, 34a) can now connect a provider with only its key, add its models
  (filled in from the cloud model sheet) or disconnect it; after Apply the change works at once, with no
  restart. Your key is saved encrypted and only ever shown as `sk-…6789`. Nothing new on the page.

## Final build of sprint 15 (after 15.4 fixes, c1180ac)

Release build `target/release/runvil-gateway.exe`, 2026-11-24 07:08: 29a-1
is done; try it with the steps in PLAN-29a-1.md ("How you try it").
