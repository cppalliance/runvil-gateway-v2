# Sprint 19 builds (2026-11-28): models and requests

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.
- **19.1, feature 27 (Security extras): the wrong-key slow-down, and the public address unlocked.**
  Through the public address, 5 wrong keys from one address within 10 minutes lock it out for 1 minute, then 2, 4… up to 60 (even the right key waits); you can now turn the public address on in Settings > Security opened from the tray.
- **19.2, features 4 and 23 (llama.cpp downloads): the llama.cpp download tightened like Cloudflare's.**
  The model server program now comes only over https from GitHub's own addresses, with at most 5 redirects, and still checked against its published checksum; the test-only address switch works only on this computer.
- **19.3, feature 12 (load settings): a model's extra options and environment reach its model server.**
  A model's `extra_args` now go last on the model server's command line (and win over the Gateway's own options), and its `env` settings are passed to it; their values never show in the log's debug output.
- **19.4, feature 12 (load settings): batch sizes, memory settings, and clear start refusals.**
  A model's batch, checkpoint, cache and memory settings (`n_batch`, `memory_mapping`, Settings' pin in memory and reserve memory) now reach its model server; if the model server refuses an option at start, the load fails with a plain message and its last output.
- **19.5, feature 12 (load settings): a model's own chat template, given as text.**
  A model's `chat_template` setting is now written to a file the model server uses (deleted again when the model stops), and a template that can't be used is refused before anything is unloaded; `POST /admin/validate-chat-template` checks one.
- **19.6, feature 12 (load settings): the list of options the model server accepts.**
  `GET /admin/llama/options` now lists every option the installed llama.cpp accepts, with its description, plus the options the Gateway manages itself; it never starts a model and never waits for an install.
- **19.7, feature 12 (load settings): load settings sent with a load request.**
  `POST /admin/load-model` now accepts a model's load settings (GPU layers, memory formats, batch sizes, memory mapping, chat template), refuses bad ones with every problem listed, and keeps good ones for that model's later loads until the Gateway stops; Workshop's plain load request works as before.
- **19.8, feature 12 (load settings): "reload needed" only when the model would really start differently.**
  A model now shows "reload required" only when it would start with a different command line or environment; a load request with new settings restarts a running model (never one answering a chat), and the model's details show the load settings it would use.
- **19.9, feature 12 (load settings): checked with a real model.**
  With the real llama.cpp and a small Qwen3 model, all of 19.3 to 19.8 worked as built: extra options and environment, batch and memory settings, a chat template, clear start refusals, the options list and restarts on new settings (14 real-model tests passed).
- **19.10, feature 14 (more chat routes): the model server's own routes, and counting a chat's tokens.**
  Programs can now ask a local model through the Gateway for its details (`/props`), its counters (`/metrics`, `/slots`), to turn text into tokens and back (`/tokenize`, `/detokenize`), and how many tokens a chat would use (`/v1/chat/completions/count_tokens`).
- **19.11, feature 14 (more chat routes): the model router's routes, the version, and a fuller /health.**
  Apps such as Open WebUI can list, load and unload local models with llama.cpp's own router routes (`/models`, `/models/load`, `/models/unload`); `/health` now lists the models and their states, and `/admin/status` and `/health` give the Gateway's version to a caller it lets in.
- **19.12, feature 14 (more chat routes): old-style completions and the Responses route.**
  Programs that use OpenAI's older `/v1/completions` or its newer `/v1/responses` can now talk to local models, and to online OpenAI-style connections, through the Gateway; both show in the request monitor.
- **19.13, feature 14 (more chat routes): Anthropic-style Messages.**
  Programs that speak Anthropic's format (such as Claude Code) can now use local models and Anthropic connections through `/v1/messages`, with token counts and every error in Anthropic's own shape; a picture link in a token count never reaches the model server.
- **19.14, feature 14 (more chat routes): checked with a real model.**
  With the real llama.cpp and a small Qwen3 model, every new chat route answered in its own format, plain and streamed, with token counts, model details, the router routes and an error in Anthropic's shape (all 21 real-model tests passed).
- **19.15, feature 31 (web search): each result's age and site name, and extra snippets.**
  Web search answers now give each result's age ("2 days ago") and the site's own name from Brave, and Brave is asked for its extra snippets so they arrive.
