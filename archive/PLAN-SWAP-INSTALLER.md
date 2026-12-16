# Plan for the Windows swap installer

Sprint 16, milestones 16.30 to 16.32 (draft by the plan helper, 2026-11-26;
**not yet accepted: nothing is built until you say OK**, ROADMAP-ORDER.md
step "6. Windows swap installer"). Windows only for now. Read at
gateway-spec `0441649` and Workshop's installer script
(`crates/workshop/desktop/installer.nsi` on runvil-workshop's `master`,
read anonymously as CLAUDE.md allows).

## In short (for you)

- **What it is:** one file, for example `Swap-In-New-Gateway.exe`, that you
  could send to Vinnie or anyone with Runvil installed. They double-click
  it; it puts the new Gateway in place of Workshop's own, keeps Workshop's
  own as a backup, and, run again, can put the old one back.
- **The new Gateway travels inside the file,** so there is nothing else to
  copy. The file checks itself before it changes anything, so a damaged
  download is refused.
- **It never stops a program, and never touches settings, models, the
  `.runvil` folder or Windows settings.** If the Gateway or Workshop is
  still running, it says how to quit them and waits for "Try again".
- **It replaces the two `.cmd` files** you use today, once you have tried
  it (question 6).
- **Form (recommended):** a small Rust program in its own new folder,
  `crates/swap-installer`. A new top-level area needs your OK (question 1).
  No new library: everything it needs is already in the Gateway's list.
- **Three milestones,** one helper each, matching the roadmap's 2 to 3
  sessions. Tests use made-up installs in temporary folders only; only you
  ever run it on a real install.
- **Your answers needed before building:** questions 1 to 4. Questions 5
  to 8 have a safe recommendation the helpers follow unless you say
  otherwise.

## What the spec and Workshop say (nothing to build here, only to respect)

- The spec does not describe this installer: it is your own step, not a
  spec feature. So its tests have no spec IDs and `not-yet-built.txt` does
  not change.
- **Workshop starts the file `runvil-gateway.exe` sitting beside Workshop
  in its own folder** (C-3.1), with no arguments (C-3.2). So swapping that
  one file is all it takes; Workshop needs nothing else changed.
- **Where Runvil is installed:** Workshop's installer puts it in
  `%LOCALAPPDATA%\Runvil` unless the person chose another folder, and
  writes the folder it used in the registry, as the unnamed value of
  `HKCU\Software\Runvil\Runvil` (the same key that holds `InstallSTT`,
  C-3.11), and as `InstallLocation` of the "Runvil" entry in Windows'
  installed-apps list.
- **Workshop's own updates and reinstall put the old Gateway back:** its
  installer copies its own `runvil-gateway.exe` over whatever is there,
  stopping any running `runvil-gateway.exe` first. After a Runvil update,
  the swap must be run again. (PLAN.md already tells you to decline
  Workshop's updates while testing.)
- **Workshop's uninstaller** deletes `runvil-gateway.exe` but not our backup
  copy, so `runvil-gateway.exe.original` would be left behind in the folder.
- **The version:** the new Gateway says `0.4.0-dev`, above the 0.3.1
  Workshop asks for (C-13.3), so Workshop shows no "old Gateway" warning.
- **Launch at Login** (C-3.10) names the file in the install folder, so if
  it is ticked, the new Gateway starts at login after the swap. The
  installer does not change it.
- **Lessons from today's `.cmd` files** (KNOWN-PROBLEMS.md, 16.1's fix): the
  check for "is the Gateway running" must look only at the Gateway in the
  install folder, never at every `runvil-gateway.exe` (test Gateways share
  the name), and must never tell anyone to end programs in Task Manager.

## Exactly what it does, step by step

**When double-clicked:**

1. **It checks itself.** The new Gateway inside it must match the checksum
   written into the file when it was made. If not: "This file is damaged.
   Download it again." Nothing is changed.
2. **It finds Runvil,** taking the first of these that holds a Gateway
   (`runvil-gateway.exe`, or a kept `runvil-gateway.exe.original`):
   - a folder given to it: dragging the Runvil folder onto the file does
     this, for people who installed Runvil somewhere unusual;
   - the folder Workshop's installer wrote in the registry (read only,
     never written; question 3);
   - `%LOCALAPPDATA%\Runvil`.

   If none: "Runvil was not found on this computer. It is usually in
   %LOCALAPPDATA%\Runvil. If you installed it somewhere else, drag that
   folder onto this file." Nothing is changed. If the folder is one that
   needs administrator rights (Runvil installed for all users, under
   Program Files), it says so and stops (later list).
3. **It asks first,** naming the folder and the version inside it:
   "Put the new Runvil Gateway 0.4.0-dev (built 26 November) into
   C:\Users\…\AppData\Local\Runvil? Workshop's own Gateway is kept, and
   you can switch back by running this file again." Yes / No.
4. **It makes sure no Gateway is running from that folder, without
   stopping anything.** It tries to open the folder's `runvil-gateway.exe`
   for exclusive use: Windows refuses that while the program runs, whatever
   its name looks like in Task Manager, and test Gateways elsewhere are not
   affected. It checks `runvil-workshop.exe` in the same folder the same
   way, because a running Workshop starts its Gateway again by itself.
   If either is running: "The Runvil Gateway is still running. Right-click
   the Runvil icon by the clock and choose Quit (and close Workshop), then
   click Try again." Try again / Cancel. It never ends a program
   (question 5).
5. **It keeps Workshop's own Gateway as the backup**,
   `runvil-gateway.exe.original` in the same folder:
   - the first time, the current `runvil-gateway.exe` is renamed to that;
   - when a backup already exists and the Gateway in place is an earlier
     new Gateway, the backup is left alone;
   - when the Gateway in place is not a new Gateway (Runvil updated itself
     since), it becomes the backup in place of the older one, so the
     backup is always Workshop's latest own Gateway;
   - when the Gateway in place is a new Gateway and there is no backup
     (copied by hand once), it warns that switching back will need a
     Runvil reinstall, and goes on only after Yes.

   It tells a new Gateway from Workshop's by a fixed mark inside the new
   Gateway's file (decision 499), never by running it.
6. **It puts the new Gateway in:** writes it beside the old one under a
   temporary name, checks the copy against the checksum, then renames it
   to `runvil-gateway.exe`. If any step fails, it puts things back as they
   were and says what happened; a half-written file is never left as
   `runvil-gateway.exe`.
7. **It says it is done:** "Done. Start Workshop as usual; it starts the new
   Gateway by itself. To go back, run this file again and choose Switch
   back."

**When run again while the new Gateway is in place:** it says the new
Gateway (and which build) is already there and offers **Switch back** (and,
when the file holds a different build, **Update to this build**).

**Switch back:**

1. Same search for Runvil and same "nothing running" check (steps 2 and 4).
2. Needs `runvil-gateway.exe.original`; without it: "Workshop's own Gateway
   was not kept here, so there is nothing to put back. Reinstall Runvil to
   get it back." Nothing is changed.
3. Removes the new Gateway (only a file carrying the new Gateway's mark is
   ever removed, so Workshop's own is never deleted), renames
   `runvil-gateway.exe.original` back to `runvil-gateway.exe`, and says
   "Done. Workshop's own Gateway is back."
4. It reminds that the `.runvil` folder is as the new Gateway left it,
   and where the backup copy is if one was made (question 4).

## What it never does

- Never stops, ends or starts any program (no Gateway, no Workshop, no
  Chrome), and never looks for programs by name.
- Never changes the `.runvil` folder: not settings, not keys, not models,
  not logs. (Only if you choose the backup in question 4 does it read that
  folder, to copy it next to it.)
- Never writes the registry and never changes Windows settings, Launch at
  Login or the installed-apps list; it only reads where Runvil is
  installed (question 3).
- Never deletes anything but a new Gateway file it can recognise; never
  touches models, the Hugging Face cache, or other apps' folders.
- Never downloads anything and never connects to the internet.
- Never changes Workshop's own files other than the one Gateway file.

## What form it takes (options weighed)

| Option | Good | Not good |
|---|---|---|
| **A. A small Rust program, its own crate (recommended)** | One file to send, the Gateway inside it; plain Windows message boxes, no console window; the same language, lint rules and tests as the rest; no new library (std, `windows-sys`, `windows-registry`, `sha2` and `dirs`, all MIT OR Apache-2.0 and already used) | A new top-level area, `crates/swap-installer`: needs your OK (question 1). Unsigned, like Runvil's own installer, so Windows SmartScreen asks "Run anyway" on other computers |
| B. Keep improving the `.cmd` files | Already work for you; no build step | Two files plus the Gateway to send; relies on PowerShell inside; hard to make fully safe (rollback, self-check, message wording); a `.cmd` from the internet scares people more than an `.exe` |
| C. An installer maker (NSIS, Inno Setup, WiX) | Familiar "installer" look | A tool to download and learn; parts of its code ship inside the result, so its license must be on CLAUDE.md's list (Inno Setup's and WiX's are not; NSIS's is, if its bzip2 option stays off); made for installing, not for "swap and keep a backup", so the logic is in its own script language, harder to test |
| D. A command in `xtask` | No new area | `xtask` is a tool for building this repo; it is never sent to anyone. It is still where the "make the one file" step goes (16.32) |

**Recommended: A**, with `xtask` only building it (`cargo xtask
swap-installer`). It is not part of the Gateway and ships separately, which
is why it gets its own area rather than living inside `crates/gateway`.

## How it is tested

- **Stand-in installs only:** each test makes a made-up Runvil folder in its
  own temporary folder (a fake `runvil-gateway.exe`, perhaps a fake
  `runvil-workshop.exe` and `.original`) and removes it afterwards.
- **A stand-in Gateway inside:** tests build installers carrying a small
  stand-in file in place of the real Gateway, so the release Gateway is
  never built or run by a test.
- **A stand-in for the registry:** as the Gateway does today (decision
  121), test builds never read the real registry.
- **A safeguard:** a test build that is pointed at the real
  `%LOCALAPPDATA%\Runvil` (asked from Windows itself, not from a variable a
  test could change) fails outright, as the Gateway's own safeguard does
  for the real `.runvil` folder (R-41).
- **"Still running":** as today's `.cmd` tests do, a copy of the test
  program named `runvil-gateway.exe` (or `runvil-workshop.exe`) runs in the
  stand-in folder and is stopped by the test that started it, by its
  handle.
- **What is checked:** every step and message above: no Runvil found,
  damaged file, first swap, second swap, a Runvil update in between, no
  backup, already in place, switch back with and without a backup, a
  failure halfway (a read-only folder) putting everything back, and that
  nothing outside the stand-in folder changed.
- **Message boxes** are not clicked in tests: the program also takes its
  answers from the command line (for example `--yes`), and the wording of
  each box is checked as text.
- Never: running it on your real install, running the `.cmd` files, or
  starting Chrome.

## What is needed from you

- Your OK on this proposal, and answers to questions 1 to 4 (5 to 8 if you
  disagree with the recommendation).
- After 16.32: a try on your own install, by double-clicking the file
  (quit the Runvil tray icon first), then switching back once and swapping
  in again. Only you run it on a real install.
- Sending it to anyone is yours: the file is made in this repo's
  `target\swap\` folder with its checksum beside it; nothing is published.

## The milestones

Each one helper, test-first, then a review by a helper that did not write
it.

### 16.30, swap installer (a): the swap, behind a command line
- The new crate (`crates/swap-installer`) and its program.
- Reading and checking the Gateway inside it (decision 498).
- Finding Runvil: a folder given, the registry value (through a stand-in in
  tests), `%LOCALAPPDATA%\Runvil`; the "not found" and "needs
  administrator" stops.
- The "nothing running" check for the Gateway and Workshop in that folder.
- The swap with its backup rules (step 5), the safe copy and the putting
  back on failure (step 6), "already in place".
- Tests on stand-in folders for each case; the safeguard.

### 16.31, swap installer (b): switch back, the messages, the backup copy
- Switch back, removing only a recognised new Gateway.
- The message boxes and their exact wording; dragging a folder onto the
  file; "Try again" while something runs.
- The `.runvil` backup copy, only if you answer yes to question 4.
- Tests for each case.

### 16.32, swap installer (c): making the one file, and your try
- `cargo xtask swap-installer`: builds the release Gateway, builds the
  installer, puts the Gateway inside it and writes
  `target\swap\Swap-In-New-Gateway.exe` with a `.sha256` file beside it;
  tested on a stand-in.
- If you agree (question 6): the two `.cmd` files and their tests are
  removed, and PLAN.md's "Each time the owner tries the new Gateway" and
  "Switching back" steps say to use the new file instead.
- The release build and the installer for you to try.

## Proposed decisions (numbered after decision 496)

497. **Its own area, `crates/swap-installer`** (if you agree, question 1);
     `xtask` only builds it. No new library.
498. **The Gateway is added to the end of the installer's file** with its
     length and SHA-256 after it, rather than compiled in, so tests can
     make installers carrying any stand-in file without building the
     release Gateway. The installer reads its own file and checks the
     checksum before changing anything.
499. **A new Gateway is recognised by a fixed mark in its file** (a short
     unique text the new Gateway carries; one line added to the Gateway if
     no such text exists already), never by running it.
500. **"Running" means the file cannot be opened for exclusive use,** for
     both `runvil-gateway.exe` and `runvil-workshop.exe` in the install
     folder; a file that cannot be checked at all counts as running (as
     the `.cmd` files do today).
501. **The backup name stays `runvil-gateway.exe.original`,** so a swap you
     already made with the `.cmd` file is understood, and switching back
     works either way.
502. **Copy, check, then rename:** the new Gateway is written as
     `runvil-gateway.exe.new`, checked, then renamed into place; on any
     failure the previous state is put back.
503. **Runvil installed for all users (under Program Files) is not
     handled:** the installer says it needs administrator rights and stops.
     Handling it goes on the later list.

## Questions for you

1. **May the installer be its own new area, `crates/swap-installer`?**
   CLAUDE.md asks your OK for a new top-level area. Recommend: yes (it ships
   separately from the Gateway; `xtask` only builds it).
2. **What should the file be called?** Recommend `Swap-In-New-Gateway.exe`,
   matching the `.cmd` file you know.
3. **May it read (never write) the registry value where Workshop's installer
   records the Runvil folder,** to find Runvil when it was installed
   somewhere else? CLAUDE.md keeps sessions away from the registry; this is
   the program reading one value on the computer where you or others run
   it, and tests use a stand-in. Recommend: yes. (Without it, people with
   an unusual folder drag it onto the file.)
4. **Should it offer to back up the `.runvil` folder first, as today's
   `.cmd` file does?** The new Gateway may write things into that folder
   (settings it saves, its own files) that Workshop's own Gateway may not
   accept after switching back. The copy would sit next to it as
   `.runvil-backup-<date>`, without downloaded models (they can be many
   GB). Recommend: yes, offered each time, default "yes"; it only reads
   `.runvil`, never changes it.
5. **If the Gateway is running, should the installer only ask the person to
   quit it, or offer to stop it?** Stopping it would mean asking the
   running Gateway to shut down, as Workshop's "Quit everything" does.
   Recommend: only ask, with "Try again" (it never stops a program; the
   lesson of 16.1).
6. **Retire the two `.cmd` files once you have tried the installer?**
   Recommend: yes, in 16.32, after your try works.
7. **A plain Windows message box, or a black console window with text?**
   Recommend: message boxes (Yes / No / Try again), friendlier for people
   you send it to.
8. **Signing the file** (so Windows does not warn "unknown publisher")
   needs a paid code-signing certificate. Recommend: not now (later list);
   recipients click "More info", then "Run anyway", as with Runvil's own
   installer.

## Later list (proposed for LATER.md)

- Runvil installed for all users under Program Files (asks for
  administrator rights).
- A signed installer file.
- Choosing the folder in a folder picker instead of dragging it onto the
  file.
- macOS and Linux versions.
- Noticing a Runvil update undid the swap, and offering to swap again.

## Done: 16.30, swap installer (a) (milestone 16.30)

What it does now, from a command line (`swap-installer [--yes] [FOLDER]`;
the message boxes come in 16.31):
- It checks the Gateway at the end of its own file (length, SHA-256, and the
  new Gateway's mark); otherwise "This file is damaged", nothing changed.
- It finds Runvil: the folder given (dragged onto it), then the registry's
  folder (read only, release builds; a stand-in in tests), then
  `%LOCALAPPDATA%\Runvil`. "Not found" and "needs administrator" (under
  Program Files) stop with nothing changed.
- It asks first; "already in place" when this very build is there.
- It stops, changing nothing, while the Gateway or Workshop runs from that
  folder (exclusive open), never ending anything; Gateways elsewhere don't
  count.
- It writes `runvil-gateway.exe.new`, checks it, then renames; a failed
  rename undoes the earlier ones. Backup rules as step 5, with the
  conductor's change for questions-in-waiting: a backup is never deleted or
  overwritten. Where step 5 would replace the older backup, the older one is
  kept as `runvil-gateway.exe.original.<yyyy-mm-dd-hhmmss>` (UTC), and the
  "Done" message says where. Only an earlier new Gateway, recognised by its
  mark, is ever replaced.
- The Gateway now carries the mark (one line in `crates/gateway/src/main.rs`).
- Test builds refuse any folder outside the temporary folder or at the real
  `%LOCALAPPDATA%\Runvil` (as Windows reports it) before looking at anything.

Files: new `crates/swap-installer` (src: lib, cli, find, messages, paths,
payload, running, safeguard, swap, main; tests/swap.rs with tests/swap/*;
README.md, AGENTS.md); `crates/gateway/src/main.rs` (the mark);
`Cargo.lock` (the new crate only, no new library).

Left: 16.31 (switch back, message boxes and Try again, the `.runvil` backup
copy, the build date in the question); 16.32 (`cargo xtask swap-installer`,
which should also refuse a release Gateway without the mark; retiring the
`.cmd` files after the owner's try). The owner to confirm the
"never delete or overwrite a backup" reading.

### 16.30 review fixes (milestone 16.30)
- A run stopped half-way (crash, power cut) is finished by running again:
  a `runvil-gateway.exe.new` left behind is reused when it matches the
  checksum and written again when it does not.
- Every rename is a move that never replaces a file (a second link, then
  the old name removed; Windows refuses a taken name at once), undo
  included.
- Right before the first rename it reads the folder again (stops with
  "changed while this was waiting", nothing changed) and checks for running
  programs again.
- A Gateway or Workshop file that cannot be checked for another reason than
  being in use (read-only, permissions) gets its own message; no swap.
- A Runvil install is a folder holding `runvil-workshop.exe`: a build
  folder with a stray `runvil-gateway.exe` is never taken for one, and a
  dragged-on folder that is not Runvil stops with a clear message.
- A test reads both sources to tie the Gateway's mark to the installer's.
- Left as before; also: moves need a drive that allows links (NTFS, where
  `%LOCALAPPDATA%` is); on another, a rename fails and is undone.

**For 16.31 (from the 16.30 re-check):** when an undo can't put something back, add "or run this file again" (a re-run finishes any half-done swap); on a drive that can't make file links, say so in plain words instead of the raw system error.

## Done: 16.31, swap installer (b) (milestone 16.31)

What it does now (still not ready to try; 16.32 makes the one file):
- Double-clicked, it asks in Windows message boxes and says how it ended in
  one; no console window. "Try again" is the box's Retry button while the
  Gateway or Workshop runs; it still never stops a program. `--yes` puts
  the new Gateway in without asking (never switches back, never waits) and
  writes the result to its output.
- Run again with the new Gateway in place: "Switch back?" (same build), or
  Yes update / No switch back / Cancel (another build). With no Gateway but
  Workshop's own kept (a run stopped half-way): Yes put the new one in / No
  put Workshop's own back / Cancel. Without a backup: "nothing to put back;
  reinstall Runvil".
- Switching back keeps the swap's rules: checks the folder and running
  programs again just before, moves that never replace a file, undone on a
  failure, only a file with the new Gateway's mark removed, and a re-run
  finishes a half-done one. Done says .runvil is as the new Gateway left it
  and names the newest copy.
- Before each swap it offers to copy .runvil (Yes / No / Cancel) to
  `.runvil-backup-<stamp>` beside it, without `models` folders and
  `*.gguf`/`*.part` files; made as `.incomplete` first, never overwriting;
  .runvil is only read. A failed copy stops before the swap.
- The question names the build date ("built 27 November 2026"), carried in
  the file's footer (format GW02).
- A failed undo says "Run this file again"; a drive that can't make file
  links is said in plain words.
- Message boxes need one small `unsafe` call (`window/show.rs`, release
  builds only); xtask's unsafe allowlist now names that one file.

Files: crates/swap-installer (new src/ask.rs, src/window.rs,
src/window/show.rs, src/runvil_copy.rs, src/swap/back.rs; changed lib, main,
cli, find, messages, payload, safeguard, swap, swap/moves, Cargo.toml,
README.md, AGENTS.md; tests: new questions.rs, switching_back.rs,
runvil_copy.rs, others updated); crates/xtask/src/checks.rs and
checks-tests.rs (the allowlist); Cargo.lock (windows-sys for this crate, no
new library).

Left: 16.32 (`cargo xtask swap-installer` writes the footer with the date;
retiring the `.cmd` files after the owner's try). Later list: a progress
window while .runvil is copied.

### 16.31 review fixes (milestone 16.31)
- In every box the default button (Enter) is the one that changes nothing:
  No, or Cancel.
- `--yes` never copies `.runvil`; the copy needs its own yes in its box.
- A junction or link inside `.runvil` is not followed (tested).
- Not done: checking free space before the copy. Windows' free-space call
  would need a second `unsafe` function, which the review said to skip; a
  full drive still stops the copy, with nothing in Runvil changed.

## Sprint 22 additions (the owner's decision 634)

For someone who already has Runvil: the file puts the new Gateway in, then
they can switch to the new Gateway or back to Workshop's own, either way, at
any time, without reinstalling or keeping the downloaded file, and it always
shows clearly which Gateway is in use.

- **A kept switcher.** Whenever the new Gateway is put in (the first swap, or
  an update to this build), the program also keeps a copy of its own file (it
  carries the new Gateway inside) in the Runvil folder as
  `Switch-Runvil-Gateway.exe`. It is written as `.new`, checked (its footer and
  payload valid, same checksum), then moved into place with the same
  never-replace moves as the Gateway. An existing `Switch-Runvil-Gateway.exe`
  is replaced only when it is a recognised installer file of another build;
  one that is this same build, or the program itself, is left alone; any other
  file of that name is never touched, and "Done" says so. If keeping the copy
  fails the swap still counts as done and "Done" says, in plain words, that
  the switcher could not be kept and why. Switching back never removes it.
- **Finding Runvil.** A dragged folder is still first; then the folder the
  program itself runs from (only when `runvil-workshop.exe` is in it, which is
  the kept switcher's case); then the registry; then `%LOCALAPPDATA%\Runvil`.
  The test safeguards judge the program's folder too.
- **"In use now".** Every question box and result box begins with one line
  naming the Gateway in the folder: "In use now: the new Runvil Gateway 0.4.0-dev
  (built 27 November 2026).", "...another build of the new Runvil Gateway.",
  "...Workshop's own Gateway.", or "...no Gateway (Workshop's own is kept as
  runvil-gateway.exe.original)." Result boxes show the state after the run;
  messages where no Runvil folder was found, or the file is damaged, have no
  such line.
- **Where the switcher is.** After a swap, "Done" ends with "To switch back or
  forth at any time, open Switch-Runvil-Gateway.exe in <folder>."; after
  switching back, "To use the new Gateway again, open Switch-Runvil-Gateway.exe
  in <folder>." (only when the kept switcher is there). The first question no
  longer says "run this file again".
- **Not done / later:** Workshop's uninstaller leaves the switcher and the
  backup behind (LATER.md). No registry writes, no Start-menu shortcut, no
  program is ever started or stopped.

## Done: 22.1, swap installer: kept switcher and "In use now" (milestone 22.1)

What it does now (decision 634):
- After a swap or an update, it keeps a copy of its own file as
  `Switch-Runvil-Gateway.exe` in the Runvil folder (written as `.new`, checked,
  moved in without replacing anything). Replaced only when it is another
  build's installer file; same build or the running program: left alone; any
  other file of that name: untouched, and "Done" says so. A failed keep does not
  undo the swap; "Done" says why.
- Run from that kept file it finds its own folder (after a dragged folder,
  before the registry and `%LOCALAPPDATA%\Runvil`), so new -> Workshop's ->
  new works with only the kept file.
- Every question and result starts with "In use now: ..." (results show the
  state after the run), and "Done" names where the switcher is, after a swap
  and after switching back.
- Test builds: the program's own folder is judged by the safeguard.

Files: crates/swap-installer: new src/switcher.rs, src/report.rs (`Report`,
`run_reporting`; `run` still gives the `Outcome`); changed lib, find
(`SWITCHER`, `Environment.program_folder`), messages, swap (`aside` shared),
main; tests: new tests/swap/switcher.rs (16 tests, plus one in program.rs), program, putting_in,
switching_back, questions, safeguard, support updated. No new library.
Left: 16.32 (making the one file; the date footer); the kept switcher is the
same file, so `cargo xtask swap-installer` needs nothing extra.

Review: a stray Switch-Runvil-Gateway.exe.<stamp> can be left if another build's switcher is running while being replaced; nothing is lost.

## Done: 22.2, swap installer: making the one file (milestone 22.2)

`cargo xtask swap-installer` now builds the release Gateway and the release
installer (`cargo build --release --locked`), refuses a Gateway without the
new Gateway's mark, adds the Gateway and its footer (GW02, with the build
date) using the installer crate's own `payload::append`, and writes
`target\swap\Swap-In-New-Gateway.exe` and `Swap-In-New-Gateway.exe.sha256`
(`<hex>  <filename>`) beside it. One copy of the footer format: xtask now
depends on the `swap-installer` crate by path (no cycle; plus `time`, already
in the workspace; no new library; Cargo.lock: xtask's two lines).
Tests (stand-in files, no release build): the footer reads back valid with
the installer's reader; a Gateway without the mark is refused; the .sha256
line matches the file. Files: crates/xtask/src/swap_installer.rs,
swap_installer-tests.rs, main.rs, Cargo.toml.
The .cmd files are not retired (waits for the owner's try). Made once:
21,708,352 bytes, SHA-256 60c4329d284dcb3b23df7f276ab6bf8eb08cd356b4c6266f0b9f800431691126.
Review fixes (22.2): the exe and .sha256 are written under `.tmp` names and renamed into place (exe first, an old pair removed first); a relative `CARGO_TARGET_DIR` is taken from the repo root for both the build and the files; `build` takes the bin name as `&str`.

## Sprint 22: the share kit (the owner's decision, 2026-11-30)

The owner prefers the two double-click files to the installer. So:
- SWAP-IN-NEW-GATEWAY.cmd and SWITCH-BACK-GATEWAY.cmd at the repo root stay,
  with their tests, unchanged.
- The installer (`Swap-In-New-Gateway.exe`, `Switch-Runvil-Gateway.exe`,
  `cargo xtask swap-installer`) goes on the later list. Its code and tests
  stay; nothing is deleted.

### 22.3, the share kit (installer feature)

`cargo xtask share-kit` makes `target\share\Runvil-Gateway-Share-Kit.zip`
and `Runvil-Gateway-Share-Kit.zip.sha256` beside it (`<hex>  <name>`), for
the owner to send to Vinnie. It builds the release Gateway the way
`swap-installer` does (same build, same mark check; no second copy of that
code). The zip holds, at its top level:
- `runvil-gateway.exe` (the release build);
- `SWAP-IN-NEW-GATEWAY.cmd` and `SWITCH-BACK-GATEWAY.cmd`, the kit's own
  copies (source: `crates/xtask/share-kit/`): the new Gateway is the
  `runvil-gateway.exe` beside the file (`%~dp0`), so they work from wherever
  the zip is unpacked; Runvil is `%LOCALAPPDATA%\Runvil`; if that folder (or
  Workshop's `runvil-gateway.exe` in it, for the swap) isn't there, each
  stops with a clear message and changes nothing. Same safe steps as the
  root files: never end a program, wait if Runvil's Gateway is running, keep
  Workshop's own as `runvil-gateway.exe.original` (the same name the root
  files and the installer use), offer the `.runvil` backup without models.
  Messages are for someone who is not the owner (no "gateway-v2 folder").
- `READ-ME-FIRST.txt`: short, plain: unblock the zip before unpacking
  (right-click, Properties, tick Unblock); quit Runvil from the tray icon
  and close Workshop; double-click SWAP-IN-NEW-GATEWAY.cmd; start Workshop;
  to go back, quit again and double-click SWITCH-BACK-GATEWAY.cmd; the
  "Windows protected your PC" warning (More info, Run anyway) and the "Open
  File - Security Warning" (Run); a Runvil update puts Workshop's own
  Gateway back (double-click the swap file again); how to check the
  checksum (`Get-FileHash`).
- `SHA256SUMS.txt`: the SHA-256 of `runvil-gateway.exe` inside the zip.

The zip is written with the workspace's `zip` library (MIT, already used by
the Gateway; no new library), under a `.tmp` name first. Tests (stand-in
folders through `SWAP_TEST_INSTALL` / `SWAP_TEST_HOME`, as the root files'
tests): the kit swap and switch-back work from an unpacked folder anywhere;
each stops with the clear message when the Runvil folder is missing; a swap
then switch-back round trip leaves Workshop's own Gateway back; the zip
holds exactly the five files and its `.sha256` matches.

## Done: 22.3, the share kit (milestone 22.3)

`cargo xtask share-kit` now makes `target\share\Runvil-Gateway-Share-Kit.zip`
and its `.sha256`, holding `runvil-gateway.exe`, the kit's two .cmd files,
`READ-ME-FIRST.txt` and `SHA256SUMS.txt`. Files: `crates/xtask/src/share_kit.rs`
(+ `-tests.rs`), `crates/xtask/share-kit/` (the kit's own files), `main.rs`,
`swap_installer.rs` (the release build, mark check, hex and `write_pair` are
now shared, not copied), `crates/xtask/Cargo.toml` (`zip.workspace`). Six
tests on stand-in folders and files. The root .cmd files and the installer
are untouched. Left: the owner runs `cargo xtask share-kit` once to make the
real zip (not run here).

### 22.3 review fixes

- Paths with `)` or `&`: all four .cmd files (kit and root) now turn on
  delayed expansion after setting their folders and print paths as `!VAR!`.
  Tests run the kit from `kit (1) & x`.
- A Runvil update no longer leaves a stale `.original`: the files read
  `runvil-gateway.exe` for the new Gateway's mark (`findstr`). Swap with an
  unmarked (updated) Workshop Gateway replaces `.original` with it (the old
  one is kept as `.previous` until the rename works); switch-back with an
  unmarked Gateway says Workshop's own is already in use and changes nothing.
  The existing tests' stand-in "new" Gateway now carries the mark.
- `.gitattributes`: the kit's .txt is CRLF; a test checks the zip's text files.
- READ-ME-FIRST.txt wording as asked; `make_zip` takes the Gateway as a slice.

## 22.4, one file that downloads the new Gateway (installer feature; the owner, 2026-12-02)

The owner asked for a single double-click file, `GET-NEW-GATEWAY.cmd`, that
fetches the share kit's zip from a shared Google Drive link and swaps it in,
so nobody unpacks a zip and everyone gets the newest build.

Source: `crates/xtask/share-kit/GET-NEW-GATEWAY.cmd` (CRLF). Made with the
Drive link filled in by `cargo xtask get-file <drive share link>`, which
writes `target\share\GET-NEW-GATEWAY.cmd`; it accepts a Drive file link
(`https://drive.google.com/file/d/<id>/view...` or `...open?id=<id>`), takes
the file id (letters, digits, `-`, `_` only) and refuses anything else. The
file's download address is `https://drive.google.com/uc?export=download&id=<id>`.

What it does, in order, with plain messages:
1. Runvil must be in `%LOCALAPPDATA%\Runvil` and its Gateway must not be
   running (same checks and messages as the kit's files); otherwise stop,
   change nothing.
2. Say which Gateway is in use now (the swap mark decides), then ask:
   S = swap in the newest new Gateway, B = switch back to Runvil's own,
   Q = quit. B works exactly like the kit's SWITCH-BACK-GATEWAY.cmd.
3. For S: download the zip with Windows PowerShell (`Invoke-WebRequest
   -UseBasicParsing`, TLS 1.2, a time limit, never default credentials)
   into a new folder under `%TEMP%`; then unpack it there (`Expand-Archive`).
4. Check it before touching Runvil: the zip unpacked; `runvil-gateway.exe`
   is there, carries the swap mark, and matches its line in
   `SHA256SUMS.txt`. This catches a broken or wrong download (a Drive page
   instead of the file, a cut-off download); it does not guard against
   someone changing the Drive file (only the owner edits it).
5. Swap in exactly as the kit's SWAP-IN-NEW-GATEWAY.cmd (the backup offer,
   keeping Runvil's own as `.original`, the after-update rule), then delete
   the temporary folder, also on failure.
Plain messages for: no internet or the address can't be reached; the link
doesn't lead to the file (not shared with "anyone with the link", or a
Google page came back); too slow (time limit); the check failed.

Tests (stand-in folders through `SWAP_TEST_INSTALL` / `SWAP_TEST_HOME`, and
`SWAP_TEST_LINK` pointing at a stand-in web server on 127.0.0.1 inside the
test that never asks for a sign-in): swap from a good zip; switch back;
refused when the zip is bad, has no marked Gateway, or its checksum is wrong
(nothing in Runvil changes, temp folder gone); a server that answers with an
HTML page; a server that never answers (time limit); Runvil missing; the
link maker accepts both Drive link shapes and refuses others. Only the owner
tries it against the real Drive link.

## Done: 22.4 (milestone 22.4)

`crates/xtask/share-kit/GET-NEW-GATEWAY.cmd` (CRLF) is built: it checks Runvil
is installed and its Gateway not running, says which Gateway is in use, and
asks S (download and swap), B (switch back) or Q. S downloads with Windows
PowerShell (TLS 1.2, 120 s limit, no sign-in) into a new `%TEMP%` folder,
unpacks, checks (marked `runvil-gateway.exe`, matches `SHA256SUMS.txt`), then
swaps as the kit does; the temp folder is always removed. `cargo xtask
get-file <Drive link>` (new `get_file.rs`) fills the address in and writes
`target\share\GET-NEW-GATEWAY.cmd`. Test-only variables: SWAP_TEST_LINK,
SWAP_TEST_TIMEOUT, SWAP_TEST_CHOICE (plus the existing two). 18 new tests (21 after the review fixes) in
`get_file-tests.rs` against stand-in folders and a 127.0.0.1 stand-in server.
Never run for real. Left: the owner tries it with the real Drive link.

### 22.4 review fixes

- The download's time limit now covers the whole download (10 minutes; the
  first answer within 120 s), so a trickling or stalling server gives "too
  slow". PowerShell missing and unexpected PowerShell failures have their own
  plain messages (an unexpected exit is never read as success).
- Runvil's Gateway is checked again just before the swap, after the download.
- 21 tests (was 18 here): trickling server, PowerShell missing, Gateway
  started during the download. The unexpected-exit case is not tested.
  The stand-in server moved to `get_file-server.rs` (file size limit).

## Done: 22.5 (sprint 22, bug fix in feature 11, loading)
The progress summary now goes idle after every load. The load clears its text when it is "Starting <name>" or that and a percent ("Starting <name> 42%"), on success, failure and cancel; another model's text (even one whose name starts with this one's) and the speech load's text stay. The text check is one shared helper (progress.rs own_text), which the download's check now also uses.
Files: crates/gateway/src/progress.rs, llama/load.rs, llama/load-tests.rs, download.rs, crates/gateway-conformance/tests/models/workshop.rs.
Left: nothing. Other clear_if calls checked; none had the same bug.
