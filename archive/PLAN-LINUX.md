# Plan: Linux Feature Parity (Feature 40 + Linux CI)

## Scope & Architectural Guardrails

- **Goal:** Bring Linux to full behavioral, telemetry, desktop-integration, and CI parity with Windows across all features built through Sprint 24.
- **Already complete on Linux:** `.tar.gz` unpacking with symlink-to-copy and `0o777` mode masking (`crates/gateway-platform/src/archive.rs:314`), `0600` owner-only atomic writes (`crates/gateway-platform/src/owner_only.rs:48`), Unix `R-41` real-home (`/etc/passwd`, `getent`) and symlink-walk test safeguard (`crates/gateway-platform/src/safeguard.rs:58`), `/sys/class/drm` + `rocminfo` GPU probing (`crates/gateway-platform/src/system/hardware.rs:140`), `xdg-open` folder reveal (`crates/gateway-library/src/reveal.rs:371`), and Linux `cloudflared` / `whisper.cpp` asset selection.
- **Workspace invariants (`AGENTS.md` / `cargo xtask tidy`):**
  - **Encapsulate platform details inside a single module boundary:** Never expose sibling `*_windows.rs` / `*_unix.rs` / `*_linux.rs` files at the parent level or leak OS differences out of a module's API. A module such as `process` (`crates/gateway-platform/src/process.rs`) or `machine` (`crates/gateway-platform/src/system/machine.rs`) owns one uniform, platform-neutral interface; if platform-specific split files are needed, keep them as private submodules inside that module's own directory (e.g., `process/windows.rs`, `process/linux.rs`), updating `UNSAFE_ALLOWED` in `crates/xtask/src/checks.rs:11` accordingly, with every `unsafe` block documented with `// SAFETY:` and `#[expect(unsafe_code, reason = "...")]`.
  - Keep `/proc` and `/sys` text parsers pure and platform-independent inside the module so unit tests run on both Windows and Linux.
  - All dependencies must pass `cargo deny check` (`deny.toml` forbids GPL/LGPL — notably ruling out `libappindicator`/GTK C bindings for the tray).
  - Never touch real host paths (`~/.runvil`, `~/.config/autostart`, `/usr/share/ollama`, `/var/lib/ollama`) in debug/test builds (`R-41`).

---

## Milestones

### L1. Green Linux `clippy` Gate & Baseline CI *(Done: `c8dfb74`)*
Eliminate the existing Linux warning debt first so every subsequent milestone runs behind a strict compiler/lint gate.

- **Work:**
  - Fix or `#[cfg(windows)]`-scope the ~20 dead-code items in `crates/gateway/src/startup/tray.rs` and `crates/gateway/src/startup/registry.rs`, plus unused imports in Windows-gated test modules across the workspace.
  - Add `ubuntu-latest` jobs for `clippy`, `docs`, and `xtask` to `.github/workflows/ci.yml:35` alongside `windows-latest`.
- **Files:** `crates/gateway/src/startup/{tray.rs,registry.rs}`, affected `*-tests.rs` files, `.github/workflows/ci.yml`.
- **Verify:** `CARGO_BUILD_WARNINGS=deny cargo clippy --locked --workspace --all-targets --all-features`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features`, and `cargo xtask tidy` pass with zero warnings on Linux.

---

### L2. Process Supervision, Orphans, Resident Memory & `SIGTERM` *(Done: `6f8e5f7`)*
Implement the Linux backend inside the `gateway_platform::process` module and wire Unix shutdown signals, keeping one uniform `process` module interface with no platform details leaking to callers.

- **Spec IDs:** `S-1.11`, `S-1.14`, `S-1.15`, `S-1.16`, `S-1.21`, `S-1.23`, `S-1.24`, `S-10.22`.
- **Work:**
  - **Module encapsulation:** Keep `crates/gateway-platform/src/process.rs` as the single `process` module facade with a platform-neutral public/crate surface. Move `crates/gateway-platform/src/process_windows.rs` to private submodule `crates/gateway-platform/src/process/windows.rs` (dropping `#[path = "..."]`) and place Linux/Unix OS internals in private submodule `crates/gateway-platform/src/process/linux.rs` (updating `UNSAFE_ALLOWED` in `crates/xtask/src/checks.rs`).
  - **Stopping a child gracefully (`S-1.20` Windows / `S-1.21` Linux & macOS):** Expose a platform-neutral child-stop helper from `gateway_platform::process` (used by `crates/gateway-llama/src/server.rs` without `#[cfg]` in `gateway-llama`): on Windows, kill immediately and wait up to `grace` (`5s`); on Unix (`S-1.21`), send `SIGTERM` and wait up to `grace` (`5s`), then if still running send `SIGKILL` and wait up to `grace` (`5s`) more.
  - **Child process trees & parent-death cleanup (`S-1.23`):** Using `libc` (already in `Cargo.lock` at `0.2.191`, MIT/Apache-2.0) inside `process`:
    - `spawn_tied` (`S-1.23`): on Linux, spawn from a dedicated immortal spawner OS thread inside `process` (because Linux `PR_SET_PDEATHSIG` fires when the *creating thread* exits, not the process) with `CommandExt::pre_exec` calling `prctl(PR_SET_PDEATHSIG, SIGKILL)` and verifying `getppid() == expected_gateway_pid`. Per `S-1.23`, if `prctl` fails on Linux, starting the child fails.
    - `spawn_tree` / `Tree` (`crates/gateway-platform/src/process.rs:135`): put the child in its own process group (`setpgid(0, 0)`) alongside parent-death cleanup, and implement `Tree::end()` via `killpg(pgid, SIGKILL)`.
  - **Process identity & orphan cleanup (`S-1.14`–`S-1.16`):**
    - Parse `/proc/<pid>/stat` (`starttime` ticks + `/proc/stat` `btime` + `_SC_CLK_TCK`) for `own_process_identity()` and `child_started_secs()` (`crates/gateway-platform/src/process.rs:697`).
    - Fix `is_pid_running(pid)` (`crates/gateway-platform/src/process.rs:737`, currently hardcoded `true`) via `kill(pid, 0)` / `/proc/<pid>/stat` check (treating zombies `state == 'Z'` as not running), enabling leftover `llama-cpu-*` cleanup in `crates/gateway-llama/src/fallback.rs:384`.
    - Implement `RunningProcess` (`open`, `started`, `program` via `/proc/<pid>/exe`, `has_exited`, `end`) using `pidfd_open` (`SYS_pidfd_open` + `SYS_pidfd_send_signal`) with start-time verification so PID reuse never kills an unrelated process.
  - **Resident memory (`S-1.11`, `S-10.22`):** Implement `child_resident_bytes()` (`crates/gateway-platform/src/process.rs:722`) by reading `VmRSS` from `/proc/<pid>/status` (or `/proc/<pid>/statm` × `_SC_PAGESIZE`).
  - **`SIGTERM` graceful stop (`S-1.24`):** Listen for `tokio::signal::unix::signal(SignalKind::terminate())` in `crates/gateway/src/startup/stop.rs:52` so systemd/logout/Workshop `SIGTERM` triggers the full stop sequence (cancelling downloads, stopping model servers, removing `gateway.json`).
  - **Update `not-yet-built.txt`:** Update `S-1.11`, `S-1.14`, `S-1.15`, `S-1.16`, `S-1.21`, `S-1.23`, `S-1.24`, and `S-10.22` accurately.
- **Files:** `Cargo.toml`, `crates/gateway-platform/Cargo.toml`, `crates/gateway-platform/src/lib.rs`, `crates/gateway-platform/src/process.rs`, `crates/gateway-platform/src/process/{windows.rs,linux.rs,procfs.rs}` (moving `process_windows.rs`), `crates/gateway-llama/src/server.rs`, `crates/xtask/src/checks.rs`, `crates/gateway/src/startup/stop.rs`, `crates/gateway-conformance/src/bin/ctrl-c.rs`, `not-yet-built.txt`.
- **Verify:** Pure unit tests on `/proc` parsers (including comm names containing spaces/parentheses like `(my (weird) bin)`); tests for `S-1.21` (`SIGTERM` then `SIGKILL` fallback) and `S-1.23` (parent `SIGKILL` kills child even when `spawn_tied` ran from a temporary caller thread); un-gate `process-job-tests.rs`, `children-tests.rs`, `children-identity-tests.rs`, `fallback-leftovers-tests.rs`, and `server-tests.rs` on Linux; add conformance test for clean `SIGTERM` shutdown.

---

### L3. System Telemetry, Mounts, Network-FS Safety & Cache Sizing *(Done: `492bada`)*
Fill in the Linux hardware/filesystem readings used by `/admin/system`, `/admin/caches`, the folder browser, and upcoming Sprint 25 memory fitting.

- **Spec IDs:** `S-2.17`, `S-2.18`, `S-12.10`, `S-18.20`, `S-19.35`, `S-19.36`, `S-19.37`, `S-19.45`.
- **Work:**
  - **CPU, RAM & disk space (`crates/gateway-platform/src/system/machine.rs`):** Keep `machine.rs` as the single `machine` module boundary (with private submodules `machine/windows.rs` — moving `machine_windows.rs` — `machine/linux.rs`, and pure cross-platform `machine/procfs.rs`):
    - `cpu()`: parse unique `(physical id, core id)` pairs from `/proc/cpuinfo` (with `/sys/devices/system/cpu/cpu*/topology` fallback, skipping offline CPUs and rejecting negative/non-digit IDs) for `physical_cores`.
    - `ram()`: parse `MemTotal` and `MemAvailable` from `/proc/meminfo` (needed before Sprint 25's `reserve_ram` and integrated-GPU shared-memory budgeting).
    - `SystemDrives` (`mount_point`, `space`): resolve mount points from `/proc/self/mountinfo` (decoding `\ooo` octal escapes, matching longest path-component prefix with last-entry-wins on overmounts) and query total/available user bytes via `libc::statvfs` (`f_blocks * f_frsize`, `f_bavail * f_frsize`).
  - **Network-FS refusal & external-drive roots (`S-2.18`, `S-19.45`):**
    - Classify Linux remote filesystem types in `/proc/self/mountinfo` (`nfs`, `nfs4`, `cifs`, `smb3`, `fuse.sshfs`, `9p`, `afs`, `ceph`, `glusterfs`, etc.) as `DrivePlace::Remote` without statting hung remote subpaths, and distinguish remote vs private symlink targets in folder browsing (`LinkRefusal`).
    - Expose Linux removable/external mount roots (`/media/*` and `/mnt/*` backed by local non-pseudo, non-remote, non-system mounts within the 2-second probe timeout; `/run/media/$USER/*` is refused as a `/run` system folder under `S-2.19`) to `crates/gateway-library/src/browse.rs`.
  - **Cache hard-link deduplication & root-device `system_disk_bytes` (`S-19.35`, `S-19.37`):**
    - In `crates/gateway-library/src/caches/measure.rs`, track `(st_dev, st_ino)` on Unix so non-HF rows count a multi-link file once all `st_nlink` names are seen across the row's roots, while Hugging Face rows and `GET /admin/caches/{key}` breakdowns count each file once on first sight (with deterministic name-sorted entries).
    - In `crates/gateway-library/src/caches.rs`, compute `system_disk_bytes` on Unix by comparing each measured root's `st_dev` against `/` instead of Windows drive letters.
- **Files:** `crates/gateway-platform/src/system.rs`, `crates/gateway-platform/src/system/machine.rs`, `crates/gateway-platform/src/system/machine/{windows.rs,linux.rs,procfs.rs,procfs-tests.rs}` (moving `machine_windows.rs`), `crates/gateway-platform/src/path_safety.rs`, `crates/gateway-library/src/{browse.rs,caches.rs,caches/measure.rs}`, `crates/xtask/src/checks.rs`, `not-yet-built.txt`.
- **Verify:** Unit tests on canned `/proc/meminfo`, `/proc/cpuinfo`, `/sys` topology, and `/proc/self/mountinfo` tables (escaped spaces, overmounts, longest-prefix, NFS/SMB mounts, `/media` & `/mnt` external roots); Unix hard-link cache-walk & breakdown tests (`s19_35_...`, `s19_37_...`); Linux conformance checks on `GET /admin/system`, `GET /admin/caches`, `GET /admin/config`, and download free-space refusal.

---

### L4. Linux Model Discovery, Archive Polish & Native Shared Libraries *(Done: `365ff33`)*
Complete model-path discovery, `.tgz` handling, and shared-library loading for `whisper.cpp` and `cloudflared`.

- **Spec IDs:** `S-3.21`, `S-13.12`, `S-19.11`, `S-23.4`.
- **Work:**
  - **System Ollama directories (`S-19.11`, `crates/gateway/src/startup/places.rs:549`):** Add `/usr/share/ollama/.ollama/models` and `/var/lib/ollama/.ollama/models` to `OtherPlaces.ollama` on Linux. **Safeguard constraint:** parameterize the system root in `Places::from_env` (defaulting to `/` in release builds and an isolated subdir under `home` in debug/test builds, or excluding non-writable system scan paths in debug builds) so `OtherPlaces::places()` never trips the `R-41` temp-dir startup refusal.
  - **`.tgz` archive extension (`S-13.12`, `S-3.21`, `crates/gateway-platform/src/archive.rs`):** Accept `.tgz` alongside `.tar.gz` in the unpacker and run the Unix exec-bit and setuid/setgid masking tests on Linux.
  - **`whisper.cpp` Linux runtime & `dlopen` (`S-23.4`, `crates/gateway-speech/src/whisper.rs:370`, `crates/gateway/src/speech/files.rs:421`):**
    - Verify `CXX_RUNTIMES` covers common distro `libstdc++.so.6` locations (Debian/Ubuntu multiarch, Arch/Fedora `/usr/lib64`, `/usr/lib`).
    - Ensure `whisper::open` loads sibling `libggml*.so` libraries from the unpacked runtime directory reliably even if `DT_RUNPATH` is missing `$ORIGIN` (preload companion `.so` files from the same directory by absolute path before opening `libwhisper.so`), and establish the same helper pattern for Sprint 25's `libggml-vulkan.so` probe.
  - **`cloudflared` on Linux (`S-3.21`):** Un-gate `crates/gateway/src/tunnel/run-tests.rs` on Linux and verify executable permissions and lifecycle on the downloaded Linux binary.
- **Files:** `crates/gateway/src/startup/places.rs`, `crates/gateway-platform/src/archive.rs`, `crates/gateway-speech/src/whisper.rs`, `crates/gateway/src/speech/files.rs`, `crates/gateway/src/tunnel/{download.rs,run-tests.rs}`.
- **Verify:** Unit + conformance tests for system Ollama discovery (`s19_11_...`), `.tgz` unpacking, Linux tunnel tests, and speech runtime load tests (`tests/speech/load.rs`).

---

### L5. Browser Launch, XDG Autostart, System Tray & Desktop Packaging *(Done: `ef0e54f`)*
Bring user-facing desktop behavior on Linux up to Windows parity.

- **Spec IDs:** `C-3.1`, `C-3.5`, `C-3.9`, `C-3.10`, `C-3.11`, `S-1.26`.
- **Work:**
  - **Default browser hand-off (`C-3.5`, `crates/gateway-platform/src/process.rs`):** Implement `browser_command(url)` on Linux by resolving non-group/world-writable (`mode & 0o022 == 0`) executable `xdg-open` from fixed trusted system paths (`/usr/bin/xdg-open`, `/bin/xdg-open`, `/run/current-system/sw/bin/xdg-open`), keeping strict `http://` single-argument validation, detached process-group spawning, and background detached-child reaping. Un-gate `crates/gateway-conformance/tests/hand_off.rs`.
  - **XDG Launch at Login (`C-3.10`, `S-1.26`, `crates/gateway/src/startup/registry/{linux.rs,windows.rs}`):** Encapsulate private Linux and Windows adapters behind `registry.rs`, reading/writing `$XDG_CONFIG_HOME/autostart/runvil-gateway.desktop` (default `~/.config/autostart/runvil-gateway.desktop`) via `gateway_platform::atomic_save` with two-layer freedesktop Desktop Entry `Exec=` escaping and `Hidden=false`. Keep `StandIn` active in debug builds (`R-41`) and `Unavailable` fallback in release builds, defaulting speech to `Speech::Included` when unconfigured.
  - **Linux System Tray (`C-3.9`, `S-1.26`, `crates/gateway/src/startup/tray/{linux.rs,windows.rs}`):**
    - Encapsulate a pure-Rust D-Bus `org.kde.StatusNotifierItem` + `com.canonical.dbusmenu` implementation over `zbus 6.6.0` (MIT — avoiding `libappindicator`/GTK LGPL dependencies and `ksni`'s unmaintained `zbus 5` advisory).
    - Reuse `tray.rs`'s platform-neutral `layout()`, `Entry`, `Choice`, and `react()` state machine with stable semantic item IDs and panel-restart recovery.
    - Degrade cleanly (log once and keep serving headless) when `$DISPLAY` / `$WAYLAND_DISPLAY` / session D-Bus or a `StatusNotifierWatcher` is absent, verified with an isolated private `dbus-daemon` round-trip test.
  - **Binary layout & desktop assets (`C-3.1`, `C-3.11`):**
    - Verify `runvil-gateway` carries its execute bit (`C-3.1`), commit `crates/gateway/assets/runvil-gateway.png`, and provide `settings_desktop_entry` (`C-3.11`; release/installer staging tracked below).
- **Files:** `crates/gateway-platform/src/process.rs`, `crates/gateway/src/startup/registry.rs`, `crates/gateway/src/startup/registry/{linux.rs,windows.rs}`, `crates/gateway/src/startup/tray.rs`, `crates/gateway/src/startup/tray/{linux.rs,linux/menu.rs,linux/watcher.rs,windows.rs}`, `crates/gateway/assets/runvil-gateway.png`, `Cargo.toml`, `crates/xtask/src/checks.rs`, `crates/gateway-conformance/tests/hand_off.rs`, `not-yet-built.txt`.
- **Verify:** `cargo deny check`; unit tests for `.desktop` autostart escaping (`desktop-file-validate`), headless tray fallback, and private `dbus-daemon` SNI + `dbusmenu` round-trip; `hand_off` and `C-3.1` conformance tests passing on Linux.

---

### L6. Test Audit, `not-yet-built.txt` Updates & Required Linux CI *(Done: `63e8a4c`)*
Lock in parity so Linux and Windows stay permanently in sync.

- **Work:**
  - **Audit all remaining `#[cfg(windows)]` tests:** Enable every cross-platform behavioral and conformance test on Linux (`C-1.3` `0600` permissions on `gateway.json`, `S-3.16` `0600` permissions on `api-keys.toml`, `S-2.13` `secret.key`, `downloads/remove.rs`, `models/validate.rs`, Unix `.tar.gz`/script fake archives in `gateway-fakes`), leaving `#[cfg(windows)]` strictly on Win32-only mechanics (UNC/drive-letter syntax, 8.3 short names, DACL SDDLs, `HKCU` registry, `.cmd` stand-ins).
  - **Update `not-yet-built.txt`:** Narrow dual `"Linux and macOS"` partly-built notes (`S-1.11`, `S-1.14`–`S-1.16`, `S-1.21`, `S-1.23`, `S-1.24`, `S-2.17`, `S-3.16`, `S-3.21`, `S-12.10`, `S-19.35`, `S-19.45`, `C-1.3`, `C-3.1`, `C-3.9`, `C-3.10`) to `"macOS"` where macOS remains untested, and remove IDs now 100% covered (`S-13.12`, `S-19.11`).
  - **Full Linux CI matrix (`.github/workflows/ci.yml`):** Add `test-linux` (`cargo nextest run --locked --workspace --all-features`) on `ubuntu-latest` and include all Linux Rust jobs (`clippy-linux`, `docs-linux`, `xtask-linux`, `test-linux`) in `ci-green.needs`.
- **Files:** `crates/**/tests/**`, `crates/gateway-fakes/**`, `crates/gateway-library/src/found.rs`, `crates/gateway-platform/src/safeguard.rs`, `not-yet-built.txt`, `.github/workflows/ci.yml`.
- **Verify:** Full canonical verification suite green on Linux (`4,067` `nextest` tests, `clippy` debug + release, `fmt`, `doc -D warnings`, `deny`, `xtask tidy`, `149` `xtask` checks).

---

## Remaining Follow-Ups Outside `L1`–`L6` (Tracked in `not-yet-built.txt`)

- **`S-19.47` (Linux file-manager file selection):** Selecting the revealed file via `org.freedesktop.FileManager1` (`ShowItems`) and WSL `explorer.exe` before falling back to `xdg-open` on the parent directory (`S-19.32`).
- **`C-3.11` / `C-13.1` (Linux release/installer packaging):** Staging `runvil-gateway.png` beside the installed release binary and writing the launcher `.desktop` entry during installation.
- **`S-23.4` (`--profile real` live-network smoke run):** Loading an upstream release Linux `whisper.cpp` binary end-to-end on real hardware (currently verified with compiled `.so` stand-ins).
- **macOS parity:** Separate stage-6 platform items recorded under `"macOS"` in `not-yet-built.txt`.

---

## Dependency Order

```text
L1 (Green clippy + CI lint gate: c8dfb74)
 ├──► L2 (Process trees, /proc identity & RSS, SIGTERM: 6f8e5f7)
 ├──► L3 (CPU/RAM/statvfs, mountinfo, network-FS, hard-link cache sizing: 492bada)
 ├──► L4 (System Ollama paths, .tgz, whisper.cpp dlopen, cloudflared: 365ff33)
 └──► L5 (xdg-open browser, XDG autostart, SNI tray, desktop assets: ef0e54f)
        └──► L6 (Un-gate tests, update not-yet-built.txt, ubuntu-latest nextest CI: 63e8a4c)
```
