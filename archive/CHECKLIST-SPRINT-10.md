# Things to try from sprint 10 (2026-11-21 evening)

Sprint 10 built feature 9 (llama.cpp: the newest build, picked for this
computer) in parts. The new build is `target\release\runvil-gateway.exe`.
Put it in place with SWAP-IN-NEW-GATEWAY.cmd and go back with
SWITCH-BACK-GATEWAY.cmd, as before. Everything below uses your real
`.runvil` folder, so only you do it, and only after the swap.

Good to know first: a llama.cpp that is already installed is never changed
unless you ask (S-13.20). So just starting the new Gateway looks the same
as before; the new parts show when you ask for them below.

## 1. What llama.cpp would you get, and is there an update?

1. Start Workshop (with the new Gateway swapped in) and open the Gateway's
   Settings page once, so your browser is signed in.
2. In the same browser, open `http://127.0.0.1:<port>/admin/llama/update`
   (the port is the one in the Settings page's address).
3. You should see the build you have, the newest llama.cpp release, whether
   an update is available and how big it is. On this laptop the build
   should be "vulkan".
4. Open `http://127.0.0.1:<port>/admin/llama/backend` the same way: the
   builds this computer can use (cpu and vulkan here; cuda and rocm marked
   not available, with the reason).

## 2. The install command

Close Workshop first. Then, in a Command Prompt in the Gateway's folder
(`%LOCALAPPDATA%\Runvil`):

1. `runvil-gateway.exe --install-llama-cpp`
   It prints each step (graphics card, release, downloading N%,
   unpacking, trying) and ends with "installed". It installs the newest
   llama.cpp in place of the one you have (the old one is kept until the
   new one works). About 30 to 60 MB.
2. `runvil-gateway.exe --install-llama-cpp --backend cuda`
   This laptop has no NVIDIA card, so it should refuse with a plain reason
   and change nothing.
3. `runvil-gateway.exe --install-llama-cpp --backend nonsense`
   It should print the reason and the usage text.
4. Start Workshop again and load a model: it should work as before, now on
   the newest llama.cpp.

## 3. If something looks wrong

Run SWITCH-BACK-GATEWAY.cmd, and tell the next conductor what you saw
(the command's printed lines, or the page's message).
