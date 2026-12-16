# Sprint 20 builds (2026-11-29): dictation

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last. The plan is PLAN-32.md; dictation can first be
tried in Workshop after 20.10.
- **20.2, feature 32 (dictation, page): the sketch of speech models in Profiles.**
  Open sketches/profiles-speech.html: the "speech" tag on a profile card, speech models in the tick list with what each does (fast, accurate), and a plain hint instead of an error when you untick them in the wrong order. Nothing of the Gateway itself changed, so there is no new build to try. You approved the sketch as drawn (decision 626).
- **20.1, feature 32 (dictation): the Gateway knows about speech settings, and reports them.**
  `/admin/status` now shows a `speech` part and the list of what the Gateway can serve; the dictation address answers (with "not ready yet" for now) and needs the key, and other websites can't open it. Nothing for dictation is downloaded yet.
- **20.3, feature 32 (dictation): the Gateway can tell which speech program suits this computer.**
  It picks the NVIDIA build only when the card, its driver and `CUDA_VISIBLE_DEVICES` allow it, otherwise the plain processor build (a computer without an NVIDIA card gets that one). Nothing is downloaded yet, so there is nothing new to try.
- **20.4, feature 32 (dictation): Vinnie's connection to the speech program and its two workers are in.**
  The Gateway now contains the code that opens whisper.cpp and runs the fast and accurate passes on their own threads; nothing uses it yet, so there is nothing new to try.
- **20.5, feature 32 (dictation): Vinnie's whisper back end and the holder for the running speech program are in.**
  The fast and accurate passes, the vocabulary hint (cut to fit, with one warning in the log), and the guard against made-up words are ported; nothing uses them yet, so there is nothing new to try.
- **20.6, feature 32 (dictation): a profile with speech models now downloads and starts them.**
  When the Gateway starts with such a profile it fetches the speech program and models (checked against their checksums, resumed after a stop) and shows "speech ready" in its status; a failure is logged and the Gateway keeps working. Dictation itself still answers "not ready" until 20.10.
- **20.7, feature 32 (dictation): Vinnie's sound handling and text logic are in.**
  Turning Workshop's sound into what whisper hears, splitting speech at pauses, and agreeing the fast text over time are ported with their 143 tests; nothing uses them yet, so there is nothing new to try.
- **20.8, feature 32 (dictation): Vinnie's take logic and the accurate passes are in.**
  How a spoken stretch is held, corrected by the accurate model and turned into the final words is ported with its 85 tests; nothing uses it yet, so there is nothing new to try.
- **20.9, feature 32 (dictation): the dictation messages are in, word for word as Workshop expects.**
  Every message Workshop sends is read and every refusal answered as the spec says; every message the Gateway sends matches Workshop's own examples exactly. Nothing uses it yet; 20.10 connects it all.
- **20.10, feature 32 (dictation): dictation works: Workshop's microphone button can talk to this Gateway.**
  With a profile that names speech models, the Gateway serves the live dictation connection Workshop uses (with your key), types words while you speak and corrects them afterwards; up to 8 at once, other websites can't open it, and a stop closes it cleanly. The first build you can try dictation with.
- **20.11, feature 37 (for dictation): speech models can be added, changed and removed through the Gateway's settings routes.**
  `/admin/stt-models` lists, adds, changes and removes speech models (taking effect at the next start); removing the fast model while an accurate one needs it is refused in plain words, never a raw error (old bug runvil-gateway#29). No page change yet.
- **20.12, features 32 and 35 (the page): speech models in Profiles, the Engines note, and "API Keys".**
  Profiles now shows speech models with a "speech" tag and lets you tick a fast and an accurate one, as in the sketch you approved (with a plain hint instead of an error); Settings > Engines lists the engines coming later; Settings > Secrets is now called "API Keys".
- **20.13, feature 32 (dictation): checked with real speech.**
  With the real speech program on this laptop's processor and the two recommended models, Kennedy's public recording came back as "And so, my fellow Americans, ask not. What your country can do for you. Ask what you can do for your country."; speech was ready in 13 seconds, and the Gateway kept answering instantly (3 ms at worst) during a 30-second piece of sound. Dictation is finished.

## How to try dictation in Workshop (from 20.13's build)

1. Stop the Gateway from its tray icon, then double-click
   SWAP-IN-NEW-GATEWAY.cmd in this folder.
2. Start Workshop as usual (it starts the new Gateway).
3. On the Gateway's page, open Profiles and edit the profile you use: tick
   a fast speech model ("whisper-base-en") and an accurate one
   ("whisper-small-en"), save, and Apply. (If no speech models are listed,
   your settings have none; tell the next session and it adds the two
   recommended ones for you.)
4. Speech changes take effect at the next start: stop the Gateway from the
   tray again and start Workshop again.
5. The first time, the Gateway downloads the speech program and models
   (about 0.65 GB); the page's progress line shows it. Wait until it
   finishes (a few minutes).
6. In Workshop, click the microphone button and speak: words appear while
   you talk and are corrected when you stop.
7. To go back to Workshop's own Gateway: stop the Gateway from the tray and
   double-click SWITCH-BACK-GATEWAY.cmd.
