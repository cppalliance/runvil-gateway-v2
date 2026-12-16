## Done: the .tar.gz fix (2026-12-04)

**What the Gateway now does.** The automatic llama.cpp install can unpack the
Linux release files (`llama-<tag>-bin-<system>.tar.gz` and
`cudart-llama-<tag>-bin-<system>.tar.gz`) as well as `.zip`, for both the
build (S-13.12) and NVIDIA's libraries beside it (S-13.17). The kind is told
by the file name's ending; anything else is refused with "only .zip and
.tar.gz files can be unpacked" (before the staging folder is emptied).

**Checks, as for zip.**
- The checksum check happens at download (`fetch.rs`), by content and for any
  file name, so a `.tar.gz` is checked before it is ever unpacked. A new test
  proves it (`s13_11_a_tar_gz_with_the_wrong_checksum_is_refused`).
- Every entry name (and every link target) is judged before anything is
  written, with the same `stays_inside` rule on the raw bytes: absolute,
  rooted, drive, `..` and NUL are refused.
- Files are written by us, never by the tar library's own unpack. Unix
  permissions (exec bits) are kept on Unix.
- Links are never created. Each symlink or hard link becomes a copy of the
  plain file it names. Targets that are absolute, rooted, drive or `..`, or
  that name no file in the archive (or loop), refuse the whole unpack.
- Devices, fifos, sparse files: refused ("not a file, folder or link"). A
  pax global header entry is skipped.

**Proposed decisions.**
1. Links become copies (simplest safe choice); a link may come before its
   file and may name another link (`libfoo.so -> libfoo.so.0 -> libfoo.so.0.1`).
2. Devices, fifos and sparse entries refuse the unpack rather than being
   skipped.
3. The kind is read from the file name, not the file's bytes.

**The program lookup.** `place::program_in` already searches folders breadth
first, and the record stores the program's path relative to the staging
folder, so a top-level folder inside the archive (`llama-b1234/llama-server`)
works with no change. Libraries sit beside the program as in the archive.

**Outside tests.** None added: the conformance tests choose the file by the
machine's own platform, and a fake release serving a `.tar.gz` would need a
fake platform. Not built.

**Libraries.** `tar` 0.4.46 (MIT OR Apache-2.0, default features off, so no
xattr), `flate2` 1.1.11 (MIT OR Apache-2.0, `zlib-rs`, already in the tree
through zip). New indirect: filetime 0.2.25, plain 0.2.3, redox_syscall
0.9.5, windows-sys 0.59.0 (a second version) and their small helpers; all
accepted by `cargo deny check licenses`.

**Files touched.** `Cargo.toml`, `Cargo.lock`, `crates/gateway/Cargo.toml`,
`PLAN.md` (library rows), `crates/gateway/src/llama/unpack.rs`,
`unpack-tests.rs`, `fetch-tests.rs`. No file passed 500 lines (unpack.rs 300,
unpack-tests.rs 434); no split needed.

**Not run here.** The exec-bit test (`s13_12_a_tar_gz_keeps_the_exec_bit`) is
Unix-only, so it does not run on this Windows laptop.

**Review fixes (same day).** Every link is now settled against the archive's
own entry list in the checking pass, so a bad link (missing, loop, folder)
refuses the unpack with nothing written, also in `unpack_beside`. Links can
only name files the archive itself holds. Permissions are masked with 0o777
(no setuid, setgid or sticky), for zip too. New tests: nothing written after a
bad link, GNU long name and pax path with `..` refused, specific link
reasons. Unix-only: the setuid test also does not run here.
