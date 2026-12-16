# Sprint 13 builds (night of 2026-11-22)

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.

- **7:19 PM, 13.1, feature 26: the drive check when the settings file is read at start.**
  The Gateway never reads its settings file from another computer, a device or another
  app's private folder, nor one over 1 MB. Nothing new to see on the page.
- **8:02 PM, 13.2, feature 26 part b (second half): the settings view, behind the scenes.**
  The Gateway can now show all its settings with where each comes from and when a change
  takes effect; every key shows as "***". The Settings page uses it in a later part.
- **9:03 PM, 13.3, feature 26 part c: checks on a model's extra options and chat template.**
  At start the Gateway now refuses hand-written model options that point at another computer
  or another app's folder, and chat templates that are too large; nothing new on the page.
- **10:09 PM, 13.4, feature 26 part d: settings changes can be staged, reviewed and undone.**
  Behind the scenes, a settings change can now be prepared, looked over and dropped before it
  takes effect, keeping your comments; saving it comes next. Nothing new on the page.
- **10:58 PM, 13.5, feature 26 part e: a staged settings change can be saved.**
  Saving writes the settings and keys safely, even if the Gateway stops partway, and won't
  overwrite a hand edit made since; most changes still need a restart until part f.
- **12:13 AM, 13.6, feature 26 part f: saved settings take effect without a restart where they can.**
  Feature 26 is now finished behind the scenes: a new model entry can be loaded at once, and
  a removed one stops taking chats. The Settings page's part needs a sketch first.
- **12:48 AM, 13.7, feature 3: your three answers from sprint 10.**
  A "#" link inside a model card now jumps within the card instead of opening Local; a model
  whose header can't be read loads with 32,768 tokens; this computer's addresses skip any proxy.
- **1:40 AM, 13.8, feature 37a part a: settings carry a revision number.**
  Two programs changing settings at once can no longer overwrite each other unknowingly: a
  change made from an out-of-date copy is refused. Nothing new on the page.
- **2:40 AM, 13.9, feature 37a part b: refusals point at the setting they are about.**
  When a settings change is refused, each problem now names the exact setting it concerns,
  ready for the page to highlight later. Nothing new on the page yet.
- **3:23 AM, 13.10, feature 37a part c: trial runs for settings changes; the final build of sprint 13.**
  A settings change can now be checked without saving it, and the review shows who staged
  each change. Nothing new on the page.
