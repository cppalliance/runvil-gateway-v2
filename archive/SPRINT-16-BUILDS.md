# Sprint 16 builds (day of 2026-11-25)

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.
- **16.1 (test clean-up, no feature): the swap files no longer count test Gateways.**
  SWAP-IN-NEW-GATEWAY.cmd and SWITCH-BACK-GATEWAY.cmd now wait only for the Gateway in Workshop's folder;
  any other runvil-gateway.exe in Task Manager is a test Gateway: leave it running. Nothing changes in the Gateway.
- **16.2, feature 29a (question 40): a connection keeps its own address.**
  Adding models to a provider you set up with your own address (a proxy, say) keeps that address and its
  saved key; before, it switched to the provider's usual address and asked for the key again.
- **16.3, feature 34a part a: the Remote page's workings, behind the scenes.**
  The page learned to read your connections, the cloud model sheet and the waiting changes, and to apply or
  revert them; nothing you can see changes yet (the screens follow your OK on the sketch).
- **16.4, feature 34a part b: the "changes not applied" bar (your approved sketch).**
  When a setting is changed but not yet in use (for now, by Workshop or a program), every screen shows the orange
  bar with Review, Apply and Revert; keys show only as "(new key)", and a change needing a restart says so.
- **16.9, feature 29a part 29a-2 a: the Anthropic translation, behind the scenes.**
  The Gateway can now turn a chat into Anthropic's own format and turn Anthropic's answers (whole or streamed)
  back; nothing uses it yet, so Anthropic chats come with 16.10.
- **16.10, feature 29a part 29a-2 b: chats with Anthropic's own models.**
  A connection written with `protocol = "anthropic"` (PLAN-29a-2.md, "Done" note) now answers chats from Workshop,
  plain or streamed; your key goes only to Anthropic, once, and never to another address a redirect points at.
- **16.5, feature 34a part c: Add a model, Remote: the providers list.**
  The page's "Add a model" for online providers shows the cloud model sheet's providers with their real logos (where
  allowed) and their models; you can browse and tick, but adding comes with 16.7. Not on the menu until 16.6.
- **16.6, feature 34a part d: the Remote page.**
  The left menu now has Remote: your online models and your connections (each with its address and key status,
  its models under it), and "＋ Add a model" opening the providers list. Adding and removing come with 16.7.
- **16.7, feature 34a part e: adding and removing providers on the page.**
  Pick models, type your key into the masked box and press Connect, or Remove a connection (it asks first); each
  change waits in the orange bar until you press Apply. The key goes only to the Gateway and is never shown again.
- **16.15, test clean-up: a launch that waited opens nothing.**
  A second launch that finds a Gateway starting now never opens the Settings page, even when the Gateway goes live at the very moment it starts waiting (fixes the race seen in 16.7's push).
- **16.8, feature 34a part f: the whole Remote flow tested end to end.**
  A new test connects a provider on the page, applies it, and checks the model is listed and answers a chat; your "How you try it" steps (PLAN-34a.md) now match the page, with no command line and no Notepad.
- **16.17, test clean-up: a clean stop never misses a model server that is just starting.**
  If you quit the Gateway at the very moment a model is starting, the Gateway now waits for that start and stops it properly (before, it could exit without stopping it or tidying its record).
- **16.18, spec update fixes part 1: small matches to the new spec.**
  A blank Origin is refused with the spec's exact words; the ID check knows about IDs the spec has removed; the llama.cpp install's "not built yet" behaviour is now tested.
- **16.19, spec update fixes part 2: the stall clock starts at the first real word.**
  Blank or empty events a model server sends before it starts answering no longer start the 2-minute stall clock early; the first-word limit still applies, so a silent server can't hang a request.
- **16.20, spec update fixes part 3: model entries.**
  A model's "several tool calls" setting is now used (on by default for chat models); a chat template path starting with `~` means your home folder; a checksum with spaces around it is accepted.
- **16.21, spec update fixes part 4: references in keys.**
  A key box holding `${...}` anywhere (like `sk-${X}`) is now refused instead of being saved as a key, with the spec's words; references still go only into gateway.toml by hand (your decision 485).
- **16.22, spec update fixes part 5: trust when the Gateway is shared on your network.**
  When the Gateway listens beyond this computer, a request only counts as coming from the Gateway's own address if it names this computer; a website using another name can never borrow that trust. Nothing changes for Workshop or for the usual setup on this computer only.
- **16.23, spec update fixes part 6a: the tray says why serving stopped.**
  After a serving error the tray shows a second line with the reason (like "Port 52011 is in use"); if the port can't be used at start, the Gateway now stays in the tray to tell you, instead of vanishing. Pushed together with 16.24.
- **16.24, spec update fixes part 6b: a stopped Gateway makes way for a fresh one.**
  After a serving error the Gateway stops its models, removes its address file and lets go, so Workshop can start a fresh Gateway; the old tray icon then leaves by itself (your decision 485). It first waits up to 10 minutes for a llama.cpp install still running (your decision 486).
- **16.14, feature 34a follow-up: Settings > Engines.**
  The Settings section "llama.cpp" is now called Engines, with llama.cpp shown inside it under its own heading (your decision 479); everything in it works as before.
- **16.11, feature 29a part 29a-2: model entries and one connection, read and changed.**
  Behind the scenes, the Gateway can now list, add, change and remove model entries one at a time, and read or change one connection; moving a connection to a new address always asks for its key again. No screens yet.
- **16.12, feature 29a part 29a-2: every saved key in one place.**
  Behind the scenes, the Gateway can list all its saved keys (only "set", "missing" and a short hint, never the key) and set or clear each one; keys are kept exactly as typed. No screen yet.
- **16.13, feature 29a part 29a-2: Anthropic on the Remote page.**
  Anthropic is now offered in "＋ Add a model": tick its models, paste your key, Connect and Apply, and chat with it in Workshop like the others. An empty message you send is left out of an Anthropic chat (your decision 477).
- **16.25, feature 31 part a: web search settings.**
  Behind the scenes, the Gateway now reads the web search settings and key (re-read at each Apply, never written to the log) and checks a search request's values; the search itself comes in 16.27.
- **16.26, feature 31 part b: web search results cleaned.**
  Behind the scenes, search results are now read and tidied (markup and tracking removed, lengths limited, your domain lists and per-site limit applied); reading Brave's titles and descriptions waits for your answer about Brave's pages.
- **16.27, feature 31 part c: the web search route.**
  The Gateway now answers web searches (`/v1/tools/web_search`) through Brave with your key, within its time limits, for apps on this computer; tested only against a stand-in Brave. Titles and descriptions wait for your answer about Brave's pages.
- **16.28, feature 31 part d: when Brave fails.**
  Brave's own errors are passed on with your key hidden; a slow, broken or oversized answer gives a clear error; a redirect never carries your key elsewhere and never reaches this computer or your home network.
- **16.29, feature 31 part e: web search checked with Workshop's own search code.**
  Workshop's real search client was tested against the Gateway (with a stand-in Brave); "How you try it" in PLAN-31.md tells you how to turn web search on with your Brave key (one Notepad step until feature 35).
- **16.33, feature 10 part a: the model list shows short names.**
  A model found on disk now shows in Workshop's model list by its short name (like `Hand-Q4_K_M`), never its file path, with its quant and context size; errors no longer reveal file paths either. Old long names still work.
- **16.34, feature 10 part b: aliases.**
  Nicknames for models written in your settings file (`[[alias]]`) now work in chats, the model list and model details, local or online; every place now finds a model by name the same way.
- **16.35, feature 10 part c: forgiving model names.**
  With the key, a chat or load can name a model loosely (any letter case, `org/repo`, the folder's name, `:latest`); asking for a quant you don't have lists the ones you do. Apps without the key still need the exact name.
- **16.36, feature 10 part d: one model by name, and short names in replies.**
  Apps can now ask about one model by name (`/v1/models/<name>`), name a downloaded model by just `org/repo`, and read a model's chat template; a chat with a model found on disk now names it by its short name in the reply, never its file path (your decision 512).
- **16.37, feature 10 part e: asking about a model that isn't downloaded yet.**
  Model details for a Hugging Face name like `org/repo` that isn't on the computer now ask Hugging Face whether it has GGUF files, a vision part, or is an embedding model, without downloading anything, within 15 seconds. Feature 10 is done except what later features bring.
- **16.38, feature 31 part f: search results get titles and descriptions; no unencrypted key.**
  Web search results now come back with their titles and descriptions (cleaned); a web search address with plain `http://` is refused unless it is on this computer, so your Brave key is never sent unencrypted (your decision 512).
- **16.39, feature 38b part a: the settings file described.**
  The Gateway now describes every setting in its settings file (type, range, default, when a change takes effect) at `/admin/schema` and in `docs/config.schema.json`; the Settings > API screen will show it.
- **16.40, feature 38b part b: every model and connection entry described too.**
  The settings description now covers the model, alias, connection, profile and speech entries as well, every key with its words from the spec; it never refuses a file the Gateway itself accepts.
- **16.41, feature 38b part c: Settings > API, the routes.**
  Settings now has an API section listing every route of the Gateway, grouped and searchable, with each route's details and examples (your approved sketch); inside Workshop's panel it tells you to open Settings from the tray.
- **16.42, feature 38b part d: Settings > API, the settings reference.**
  The API section's second tab now lists every setting of your settings file, section by section, with what it means, its default, what values it takes, when a change takes effect, and which ones are secret or hand-edit only.
- **16.43, feature 38b part e: the API reference on its own page.**
  The same API reference now also opens on its own page (`/docs`, "Open in a new tab ↗" in Settings > API); only this computer can open it. Settings > API is done (your approved sketch).
- **16.44, feature 22 last part a: each model folder reports how it's doing.**
  Behind the scenes, the Gateway now tells the page each model folder's status (fine, missing, no permission, slow…) and which models it holds; a hanging drive never stops the page loading. The Model folders screen comes in 16.46.
- **16.45, feature 22 last part b: model folder changes take effect at Apply.**
  Adding or removing a model folder now takes effect when you press Apply, with no restart; a new folder is checked first, and a slow drive can't make the page hang.
- **16.46, feature 22 last part c: the Model folders screen.**
  Local now has a "📁 Model folders" button: see each folder's status and how many models it holds, type a folder to add, switch "include subfolders", or remove one; each change waits in the orange bar until you press Apply (your approved sketch). Browse… comes next.
- **16.47, feature 22 last part d: Browse… for a model folder.**
  On the Model folders screen, "Browse…" opens a folder window: click into folders, go up, show hidden ones, and "Use this folder" to add it. Model folders are done except the "Slow" limit, which waits for your answer.
- **16.30, the Windows swap installer part a: the swap itself.**
  Behind the scenes, the installer program can now find a Runvil install, check itself, ask, make sure nothing is running, and swap in the new Gateway safely (a re-run finishes a half-done swap; no backup is ever deleted). Its windows come in 16.31; not ready to try yet.
- **16.31, the Windows swap installer part b: its windows and Switch back.**
  The installer now talks in Windows message boxes (Enter always picks the safe answer), offers to switch back when run again, and can copy your .runvil settings folder first (models left out). The file to try comes in 16.32.
- **16.48: API in the menu, Expand/Collapse all, and "Slow" model folders.**
  API is now its own menu item (between Logs and Settings once those exist), with "Expand all" and "Collapse all"; a model folder that takes over 5 seconds shows an amber "Slow" pill and never holds up the page or Workshop's model list.
