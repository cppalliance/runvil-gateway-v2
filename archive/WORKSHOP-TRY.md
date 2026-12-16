# The Workshop try (end of every sprint)

The owner's order (2026-12-03): at the end of each sprint, after the last
push, the owner tries the new Gateway with Workshop for about 5 minutes.
Today's two real bugs (the stuck "Gateway activity" bar, the model not
listed) were found only this way. The conductor sends these steps in full,
in one message, with the File Explorer window already opened on the file
(reveal_path), and fills in anything the sprint changed. The owner reports
in plain words; the conductor turns anything wrong into a test-first fix.

## Steps for the owner

1. **Close Workshop:** click the X in its top-right corner.
2. **Quit Runvil's Gateway:** at the far right of the taskbar (bottom of
   the screen, next to the clock), click the small **^**, right-click the
   orange **"P"** icon, click **Quit**. If there is no orange "P", go on.
3. **Swap in the new Gateway:** in the File Explorer window the conductor
   opened, double-click the highlighted **`SWAP-IN-NEW-GATEWAY.cmd`**
   (`C:\Users\cleanroom\Documents\gateway-v2`). Press **Y** if it asks
   about a backup, then any key when it says "Done".
4. **Start Workshop** the usual way.
5. **Look at the bottom-right of Workshop:** if the green-and-black
   "Gateway activity" bar shows, it should stop within about a minute.
6. **Load the model:** on the Gateway's page (orange "P" icon > open the
   page), **Local** in the left menu, click **Load** on Qwen3-4B, unless
   it is already loaded (it loads by itself only if the "default" profile
   names it, as the spec says).
7. **Pick the model in Workshop:** click **Select a model**; Qwen3-4B
   should be in the list. Pick it.
8. **Ask something short:** type `hello` and press Enter. An answer
   should come back within a few seconds.
9. **Anything this sprint added** (the conductor writes these lines in).
10. **Tell the conductor:** "all fine", or what looked wrong (a
    screenshot helps: **Windows key + Shift + S**, drag over the window,
    **Ctrl + V** in the chat).

To go back to Runvil's own Gateway at any time: steps 1 and 2, then
double-click **`SWITCH-BACK-GATEWAY.cmd`** in the same folder, then start
Workshop.
