# Sprint 14 builds (day of 2026-11-23)

Each finished piece gets a fresh release build (try it with
SWAP-IN-NEW-GATEWAY.cmd; go back with SWITCH-BACK-GATEWAY.cmd) and two lines
on what's new. Newest last.
- **5:02 AM, 14.1, feature 26: keys in extra headers and a model's settings are hidden.**
  Keys written in a connection's extra headers or a model's environment settings now show as
  "***" everywhere, like other keys. Nothing new to see on the page.
- **6:04 AM, 14.2, feature 26: keys written as variables can only be added by hand.**
  A program can no longer add a variable like ${OPENAI_API_KEY} to any setting or move one to a
  new address, and messages never show a variable's value. Nothing new to see on the page.
- **7:08 AM, 14.3, feature 37a part d: a log of every settings change, and export and import.**
  The Gateway now records each settings change, who made it and any hand edit, keeping keys
  hidden; all settings can be exported and imported. Nothing new to see on the page.
- **8:20 AM, 14.4, feature 37a part e: each settings section can be read and changed on its own, and the log level is a setting.**
  Programs can now change one part of the settings at a time with every safety check; the log's
  detail level changes without a restart. Also a chat template timing fix. Nothing new on the page.
- **10:06 AM, 14.5, feature 37a part f: programs can add, change and remove settings for each model on the computer.**
  A model found on disk gets the usual starting settings; removing one also tidies the profiles and
  aliases that named it. Keys stay hidden. Nothing new on the page.
- **11:04 AM, 14.6, feature 37a part g: programs can add, change and remove aliases and profiles one at a time.**
  Every safety check and the change log apply; a profile that is running shows it needs a restart.
  Nothing new on the page.
- **12:10 PM, 14.7, feature 25 part a: the Hugging Face token can be saved, changed or removed through the settings.**
  A new token is used from the next request, with no restart; it is saved encrypted and always shown
  as "***". Nothing new on the page.
- **2:34 PM, 14.8, feature 25 part b: the Gateway can check whether a Hugging Face token works.**
  At most 3 checks an hour, answers kept in memory only, the token never shown. Also: a tool that
  freezes (like nvidia-smi) is now stopped with everything it started. Nothing new on the page.
- **4:03 PM, 14.9, feature 25 part c: the Gateway can pass Hugging Face pages through to the Settings page.**
  Only to Hugging Face's own address, never anywhere else, with the token kept hidden; nothing uses it
  yet (it waits for the full status answer, feature 14). Nothing new on the page.
- **4:48 PM, 14.10, feature 25 part d: if Hugging Face refuses the saved token, public models still load and download.**
  The Gateway reads again without the token, logs a line asking you to update or clear it, and a model
  load says so in its warning. Nothing new on the page.
- **5:29 PM, 14.11, feature 25 part e: a program can send its own Hugging Face token with a model load (final build of the day).**
  That token is used for that one load only, never saved or shown. Feature 25 is now built, apart
  from the pieces that wait for later features. Nothing new on the page.
