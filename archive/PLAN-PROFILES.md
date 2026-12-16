# Plan: Profiles as its own menu item (milestone 17.8)

ROADMAP-ORDER.md item 7d, split out of feature 35 (decision 536). Built from
the owner's approved sketch `sketches/profiles.html` and decision 538. Speech
models in profiles wait for feature 32.

## One milestone: the routes are already built

Everything the screen needs answers today (features 5, 26 and 37a):

- `GET /admin/profiles` (C-7.1): the profiles in effect, by name. Apply
  refreshes it (`settings/apply/effects.rs`, `set_defined`).
- `GET /admin/status` `profile` (C-7.2): the running profile ("Active").
- `GET /admin/config-pending` `profile.active_profile` (S-2.8): the saved
  selection ("Starts next time"); its `config.profile` is the staged list.
- `GET /admin/config` `config.profile` and `config.local_model`: the models
  of each profile in effect, and the tick list.
- `POST /admin/switch-profile` (C-7.3): Activate; refuses a profile not in
  effect with 404 `profile_not_found` (old bug #30 already has two tests).
- `PUT /admin/config?revision=` (S-2.7): New, Edit and Remove are staged
  through the page's existing stager (`services/stage-settings.ts`), which
  rewrites only `profile` and keeps every other byte; removing the last
  profile sends `"profile": null` (a `null` leaves a key out, S-2.7).
- The changes bar, Review (the Gateway already marks a change to the running
  profile "next start"), Apply and Revert are built (S-20.21).

The E-1.12 one-profile routes (`/admin/profiles/{name}`) are not used: S-20.5
names `PUT /admin/config` for this screen. So no new route: **17.8 only.**

## What the screen does (as the sketch)

- Rail item "Profiles" with the sketch's ☺ mark at order 30 (Local, Remote,
  Profiles, Logs, API, Settings), address `#/profiles`, in a browser and in
  Workshop's panel alike (every call is under `/admin/`, so it goes through
  the bridge; nothing is browser-only).
- One heading "Profiles", the spec's note right under it, "＋ New profile".
- A card per profile: name; "Active" (running); "Starts next time" (saved,
  when it differs); each model by name with "local". No model count (#28);
  "No models: nothing loads when the Gateway starts with this profile."
- Activate: `POST /admin/switch-profile`; with `restart_required` the restart
  notice "Restart the Gateway to start profile <name>."; nothing loads now
  (S-10.26). Refusals shown as red notices (S-20.6).
- Staged changes drawn on the cards (decision 538): "New, not applied yet",
  "Changed, not applied yet", "Renamed, not applied yet" with "was <old>",
  "Removed when you apply" (struck through). Activate is greyed on any card
  not in effect, with "Apply first: ..." under it (#30).
- New / Edit panel above the cards: name, tick list of the local models
  (numbered in order), Save stages, Cancel; inside Edit, "Remove profile"
  asks first in the page's own panel. Renaming or removing the profile the
  Gateway starts with shows the sketch's amber warning, nothing automatic.
- A profile keeps its model order; newly ticked models go last; models the
  tick list does not show (speech models) are kept as written.
- 412: S-20.21's words, the panel stays open with what was typed. 422: the
  message and each problem as red notices (as Model folders does).
- Asked every 5 s while showing, and at once after a staging, an Apply, a
  Revert or a switch.

## Files

New (inside the existing `screens/` and `services/` areas):
- `web/src/services/profiles.ts` (+ `.test.ts`): reads the four routes into
  one plain state; `switchProfile(name)`.
- `web/src/screens/profiles/`: `register.ts`, `view.ts` (cards, pure),
  `edits.ts` (name checks and the `profile` list change, pure),
  `controller.ts`, `draw.ts`, `draw-panel.ts`, `profiles.css`, with
  `view.test.ts`, `edits.test.ts`, `controller.test.ts`.
- `web/tests/profiles.spec.ts` (browser test, both modes; written, not run).
- `crates/gateway-conformance/tests/config/profile_screen.rs` (listed in
  `config.rs`).
Changed:
- `web/src/core/notices.ts` (+ test): `clearRestart()` (decision 4 below).
- `web/src/services/changes.ts`: `/admin/profiles` and `/admin/status` also
  read again after Apply and Revert.
- `web/src/main.ts` (or wherever screens are imported) to sign up the screen.
- Rail lists in `web/tests/registry.test.ts`, `frame.spec.ts`,
  `api-docs.spec.ts`, `logs.spec.ts`, `remote.spec.ts`; comments in the logs
  and api `register.ts` that say Profiles is not built.
- `web/dist` (rebuilt), `not-yet-built.txt`, `ISSUES-SURVEY.md` rows #27,
  #28, #30 (test names).

## Tests first (each seen failing before the code)

Node unit tests (run): `s20_22_c7_1_...` reading the four routes into
cards; `s20_22_c7_2_` Active and "Starts next time"; `s20_22_d538_` a
profile waiting for Apply has Activate greyed (#30, issue address in a
comment, R-93); renamed/changed/removed cards; `s20_22_` no model count
(#28); `s20_22_s2_5_` name checks (empty, spaces around, `.`/`..`, `/` or
`\`, used already); `s20_22_d538_` order kept, new ticks last, unknown models
kept, last profile removed sends null; `s20_22_s20_21_` Save stages only
`profile`, 412 keeps the typed panel, 422 shows the problems; Remove asks
first; warnings for the starting profile; `s20_22_c7_3_` Activate sets the
restart notice, a refusal shows its message; `s20_7_` the rail order.
Browser test (written, not run): `web/tests/profiles.spec.ts`, browser and
panel: the rail, one heading with the note right under it (#27), cards,
Activate, New/Save/Apply, Edit, Remove's question, a 412, a 422, the panel's
calls through the bridge.
Outside test (already passes; the routes exist): the screen's sequence from
outside: stage a new profile with `PUT /admin/config?revision=`, switch to it
refused (404) before Apply, listed and accepted after Apply,
`config-pending` then names it as the saved selection while `status` keeps
the running one; renaming the saved profile keeps the selection and
`config-pending` still names the gone one; `"profile": null` removes them all.

## Spec IDs and not-yet-built.txt

S-20.22, S-20.21 (the switch's restart notice), S-20.7 (`#/profiles`, rail),
S-20.5 and C-8.5 (the Profiles routes), S-20.6, S-20.4, S-10.26, C-7.1 to C-7.3.
- Remove the S-20.21 line (its last part is the switch's notice).
- S-20.22 becomes "partly built: speech models in the cards and the tick list
  (feature 32, decision 538); browser tests written, not yet run".
- S-20.7: drop `#/profiles` and the rail's Profiles. S-20.5 and C-8.5: add
  `GET /admin/profiles`, `GET /admin/status`, `POST /admin/switch-profile`.

## Decisions (proposed 1 to 5; accepted by the conductor, 2026-11-27, as decisions 608 to 612 in order; 611 differs from S-20.21, SPEC-QUESTIONS row 59)

Also accepted: **613** a rename is recognised only at the same place with the same models; **614** "No local models yet." when the tick list is empty, and "Still reading the models…" (Save greyed) until the list is read.

1. The tick list shows each local model's name and its `source` (no size).
2. A model in a profile that is not a local model (a speech model) is shown
   on the card by name with no tag, and Save keeps it where it was, until 32.
3. When the saved selection names no profile in effect (after renaming or
   removing it), the screen shows the sketch's red notice "The Gateway will
   start with no profile next time: ..." whenever it first sees that, not
   only right after Apply.
4. Activating the running profile again clears the switch's restart notice
   (the sketch's choice), unless an Apply still needs a restart, in which
   case the Apply's notice comes back.
5. A rename is recognised when a staged profile takes the place (position)
   of one in effect whose name is gone; otherwise it shows as removed + new.

## Questions for the owner

None block 17.8.

## Later list

A "No profile" choice; a description per profile; moving models up and down;
speech models (feature 32, with #29); model sizes in the tick list.

## Done: Profiles screen (milestone 17.8)

What the Gateway now does: the page has a Profiles item in the rail
(Local, Remote, Profiles, Logs, API, Settings) at `#/profiles`, in a
browser and in Workshop's panel. It lists the profiles with "Active",
"Starts next time" and each model by name (no count); Activate chooses the
next start's profile and shows the restart notice (cleared again when the
running one is chosen); New and Edit open a panel with the name and a tick
list of local models (order kept, new ticks last), Save stages the whole
settings with only `profile` changed; staged profiles show on the cards
with Activate greyed until Apply; Remove sits inside Edit and asks first;
renaming or removing the profile the Gateway starts with only warns, and a
red notice says when the saved selection names no profile. Proposed
decisions 1 to 5 as accepted; decision 5 (a rename) also needs the same
models, so a profile removed and another added in its place shows as
removed and new.

Files: new `web/src/services/profiles.ts`, `web/src/screens/profiles/`
(register, controller, view, edits, draw, draw-panel, css, three unit test
files), `web/tests/profiles.spec.ts`,
`crates/gateway-conformance/tests/config/profile_screen.rs`; changed
`web/src/core/notices.ts` (`clearRestart`), `web/src/services/changes.ts`
(profiles read again after Apply/Revert), the rail lists in
`web/tests/{registry.test,frame.spec,api-docs.spec,logs.spec,remote.spec}.ts`,
`web/dist`, `not-yet-built.txt`, `ISSUES-SURVEY.md` (#27, #28, #30 rows).

Left: run the browser tests (`profiles.spec.ts`, and the rail changes in
`frame`, `api-docs`, `logs`, `remote`); speech models in profiles (feature
32, with #29); the later list above. ISSUES-SURVEY.md's summary counts
under "(b) Still waiting" were not changed.

Review follow-up (17.8): the buttons come back after a call that threw;
until the models are read, the panel says "Still reading the models…" and
Save stays greyed, so a failed read never stages a profile with no models.
