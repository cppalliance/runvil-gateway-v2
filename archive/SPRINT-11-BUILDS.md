# Sprint 11 builds (night of 2026-11-21)

Each finished feature gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.

- **11:49 PM, feature 9e (updating and switching llama.cpp while running).**
  The Gateway can now update llama.cpp, or switch to another build (for
  example processor only), while it runs, stopping models safely first.
  There is no button on the page yet (the sketch `sketches/llama-cpp.html` waits for your OK).
- **12:34 AM, feature 9f (llama.cpp release notes).** The Gateway can now
  list what each newer llama.cpp release changes, one line per release,
  with links only to GitHub. Nothing new to see on the page yet (same sketch).
- **1:25 AM, feature 9g; feature 9 is now finished.** If a model crashes the
  graphics driver on the automatic Vulkan build, the Gateway retries it once
  on the processor instead of failing. Nothing to click; it shows only in the log.
- **2:18 AM, feature 22 part a (protected folders).** The Gateway now refuses
  settings that point into another app's private folder, a network folder or
  a system folder, and says why. Nothing new on the page (sketch
  `sketches/models-on-computer.html` waits for your OK).
- **3:22 AM, feature 22 part b (Hugging Face cache).** GGUF models already
  in your Hugging Face cache now appear in the Local list and can be loaded,
  without copying; the Gateway only reads that folder and never removes from it.
- **4:12 AM, feature 22 part c (models you put in yourself).** Model files you
  drop into the Gateway's models folder now show in the Local list and load;
  helper models (speech, embeddings and similar) stay hidden from the list.
- **4:55 AM, feature 22 part d (LM Studio, Ollama, Hermes).** Models you
  already have in LM Studio, Ollama or Hermes now show in the Local list and
  load from where they are; those apps' folders are only read, never changed.
- **5:31 AM, feature 22 part e (folders you choose).** Folders listed under
  `scan_dirs` in the settings file are now searched for models (read only);
  there is no screen to add them yet (it is in the sketch).
- **6:01 AM, feature 22 part g; the final build of the night.** The Gateway
  can now open File Explorer at a model's file and say where a model is on
  disk; the "Show in Explorer" button waits for your OK on the sketch.

## Sketches waiting for your OK

- `sketches/llama-cpp.html`: llama.cpp in Settings (install, update, builds, release notes).
- `sketches/models-on-computer.html`: "Show in Explorer", cache sizes and Clear, model folders.
