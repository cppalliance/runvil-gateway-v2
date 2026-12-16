# Things to try from sprint 11 (night of 2026-11-21)

No command line and no typed web addresses: everything below is clicks.
The new build is `runvil-gateway.exe` in the project's `target\release`
folder. Put it in place by double-clicking **SWAP-IN-NEW-GATEWAY.cmd** in
the gateway-v2 folder; go back any time by double-clicking
**SWITCH-BACK-GATEWAY.cmd**. Both use your real `.runvil` folder, so only
you do this.

## 1. Look at the two sketches (nothing to install)

In File Explorer, open the gateway-v2 folder, then `sketches`, and
double-click each file. It opens in your browser. Each has a dashed box at
the top saying what's new and what was my choice, with buttons to try
different situations.

1. **llama-cpp.html**: a llama.cpp tab in Settings. Click "Update to …",
   tick "A model is answering" and click again (it asks first), tick
   "Chosen build is over 1 GB" and click Switch on cuda (it asks about the
   big download), and try the "Situation" list.
2. **models-on-computer.html**: three buttons at the top switch between
   "Show in Explorer" (in a model's panel), Caches with Clear, and Model
   folders with Browse. Tick the box to see it as inside Workshop's panel.

Tell the next conductor "OK" or what to change for each.

## 2. Models you already have now show up

1. Double-click SWAP-IN-NEW-GATEWAY.cmd, then start Workshop as usual.
2. Open the Gateway's Settings page from its tray icon (right-click the
   icon, choose Settings) and go to **Local**.
3. If you have GGUF models in your Hugging Face cache (for example ones
   downloaded by other tools), they now appear in the list without being
   copied. Try loading one.
4. If you have LM Studio, Ollama or Hermes models, they appear too, marked
   with where they came from. Try loading one.
5. Select a model from the Hugging Face cache or another app and look at
   "Remove from disk": it is greyed out, because the Gateway never removes
   other apps' files.
6. In File Explorer, open your user folder, then `.runvil`, then `models`,
   and copy any `.gguf` file into it. Back on the Local page (wait a few
   seconds) it appears as a model you put there yourself.

## 3. Nothing else should look different

Loading and chatting from Workshop should work as before. llama.cpp
updates, switching builds and release notes are built behind the scenes
but have no buttons yet (they wait for your OK on the sketch).

## 4. If something looks wrong

Double-click SWITCH-BACK-GATEWAY.cmd, and tell the next conductor what you
saw (what you clicked and the message shown).
