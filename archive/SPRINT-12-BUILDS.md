# Sprint 12 builds (day of 2026-11-22)

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.

- **7:58 AM, 12.1, feature 22 part f (Remove from disk, the rest).**
  Models you put into the models folder yourself can now be removed with
  "Remove from disk" (after its question); other apps' files never can.
- **8:34 AM, 12.2, features 9 and 22, the page: llama.cpp in Settings and "Show in Explorer".**
  To see them: open the Gateway's Settings page from the tray, click the gear
  (Settings) in the left rail for llama.cpp; on Local, pick a model for the
  new "Show in Explorer" button.
- **9:39 AM, 12.3, feature 22 part h (folder browser, behind the scenes).**
  The Gateway can now list folders and suggest ones holding models, and it never
  touches a network drive while doing so; the folder window comes with feature 26.
- **10:33 AM, 12.4, feature 22 part i (cache sizes, behind the scenes).**
  The Gateway can now measure its own caches and other tools' caches without
  changing them; the Caches screen comes after part j (Clear).
- **11:45 AM, 12.5, feature 22 part j (Clear, behind the scenes).**
  The Gateway can now clear its own caches; it refuses whenever another app's
  folder could be caught up in it. The Caches screen with its Clear button is next.
- **12:08 PM, 12.6, feature 22, the page: cache sizes and Clear.** To see it: open Settings
  from the tray, click the gear in the left rail, then System; tick a Gateway cache
  and press Clear (it asks first). Feature 22 is done except the model-folders screen.
- **12:47 PM, 12.7, feature 10's part for old settings: the model list.**
  Workshop's model list now shows what an old settings file says about each model
  (its kind, description, longest reply and default temperature).
- **1:36 PM, 12.8, feature 12's part for old settings: load settings.**
  An old settings file's per-model load settings (parallel requests, graphics
  layers, flash attention, reply length) now reach llama.cpp when the model loads.
- **2:12 PM, 12.9, feature 12's part for old settings: chat template file.**
  An old settings file's chat template file now reaches llama.cpp, after the same
  folder safety checks as everything else.
- **2:40 PM, 12.10, feature 6: the tray icon stays.** To try it: swap in the new
  build, start Workshop, choose File > Exit; the Runvil icon stays (maybe under the ^ arrow).
  Right-click it and choose Quit; it goes away when the Gateway has stopped.
- **3:35 PM, 12.11, feature 23's part for old settings: a model given as a web link.**
  An old settings file's model given as an https link with a checksum now downloads,
  is checked against its checksum, and loads. "What old settings need" is complete.
- **4:05 PM, 12.12, features 9 and 22: your small changes.** Release-note lines are
  cut at 500 characters, a scan-folder message no longer repeats itself, and Ollama and
  Hermes folders are capped at 2,000 entries each.
- **4:12 PM, 12.13 and 12.14, old bugs, second check.** 123 GitHub issues read again; of the 21
  old Gateway bugs, 13 are tested and pass, none fail, 8 wait for features not built yet
  (ISSUES-SURVEY.md). Tests only: no new build.
- **5:31 PM, 12.16, feature 26 part a: saved keys and safe saving.** Saved keys are now kept
  encrypted, the key file is locked to your account, and a settings file with no Gateway key
  gets one made and kept. Nothing new to see on the page.
- **6:06 PM, 12.17, feature 26 part b (first half); the final build of sprint 12.** The
  Gateway can list your settings' variables by name (never their values); the full settings
  view comes in sprint 13. Nothing new on the page.
