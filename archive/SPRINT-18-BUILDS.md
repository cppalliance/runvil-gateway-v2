# Sprint 18 builds (night of 2026-11-27): security

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.
- **Sketch for the owner: Settings > Secrets and Settings > Security** (sketches/settings-secrets-security.html).
  Open it in a browser and click through; the two screens are built only after your OK, everything behind them is built meanwhile.
- **18.1, feature 27 (Security extras): security headers on every answer, and chosen websites.**
  Every answer now carries the browser protections (no sniffing, no framing, no referrer, no camera/microphone/location); websites listed in `server.cors_origins` may call the Gateway from a browser, always with a key (never the sign-in or keyless trust), taking effect at Apply.
- **18.2, feature 27: named keys and the identity proof, behind the scenes.**
  Programs can now get their own key (create, list, revoke; an expiry date), kept only as a scrambled fingerprint and shown in full only once; a program on this computer can check it is talking to the real Gateway before sending its key. The screen for keys comes after your OK on the sketch.
- **18.3, feature 37 (scoped keys): each named key gets a power level, behind the scenes.**
  A named key is now "read" (look and chat), "stage" (propose settings) or "admin" (everything); the Gateway refuses anything above a key's level before it runs, and remembers when each key was last used.
- **18.4, features 37 and 27: what a "stage" key may stage, and who staged what.**
  A stage key can never send a key (a connection it adds waits for you to enter the key, marked "needs a key"), can undo only its own staged changes, and the review and change log name the key that staged each change.
- **18.5 and 18.6, feature 27: the public address through Cloudflare, behind the scenes.**
  Off unless you turn it on yourself (by hand in gateway.toml, or from Settings opened in a browser, then Apply); a program with a key can only turn it off. Through it, nothing answers without a key; the first turn-on downloads Cloudflare's program, checked against its published checksum, and it stops when turned off or when the Gateway stops. Its switch comes with the Security screen, after your OK.
- **18.7, features 27 and 35: the page's parts behind the Secrets and Security screens, behind the scenes.**
  The page can now read and save every key row, the allowed websites, the public address switch and the named keys, never keeping a key anywhere; nothing shows yet (the screens are 18.9 and 18.10).
- **18.8, feature 27: the public address is locked until the wrong-key slow-down exists (your decision 621).**
  Nobody can turn it on, not from the page, not with a key, not by editing gateway.toml (it stays off and says why); turning it off still works. The slow-down is sprint 19's first milestone.
- **18.9, feature 35: Settings > Secrets, visible.**
  Open Settings > Secrets: every connection, the Hugging Face token and the web search key with "Key set", "No key" or "Enter again"; "＋ Add key" / "Replace" open a hidden box and Save waits in the changes bar for Apply; the .env list below. The demo for Vinnie now shows it too, under "Demo with Mock Data".
- **18.10, features 27 and 35: Settings > Security, visible. Sprint 18 is complete.**
  Open Settings > Security: allowed websites (add, remove, waiting for Apply), the public address (shown locked, with the reason, until sprint 19's slow-down), and named keys (make one with a power level and expiry, see it once with Copy, revoke after a red "are you sure"). The demo shows it too; its planned "Gateway" item is now "General" (decision 622).

**Sprint 18 checkpoint (2026-11-28, about 6:30 AM):** all ten milestones pushed, every check passing; the release build is made by the last push.
To try it: run SWAP-IN-NEW-GATEWAY.cmd, open Settings from the tray, then Settings > Secrets and Settings > Security; go back with SWITCH-BACK-GATEWAY.cmd.
- **After the checkpoint (the owner's request): the demo for Vinnie shows more on Remote.**
  Seven made-up connections (OpenAI, Mistral, Anthropic, Gemini, Groq, DeepSeek, OpenRouter) and sixteen online models across chat, image, speech to text, text to speech and embedding.
- **The demo for Vinnie: more models in Local's "Add a model" (the owner's request).**
  Its search now offers fourteen made-up results (Qwen, Gemma, Llama, Mistral, Phi, DeepSeek, an embedding model, a vision model, Whisper), filtered by the typed words and the chips.
