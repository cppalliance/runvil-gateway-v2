# swap-installer

The Windows swap installer (`archive/PLAN-SWAP-INSTALLER.md`): one file, `Swap-In-New-Gateway.exe`, that puts
the new Gateway in place of Workshop's own `runvil-gateway.exe` in an
existing Runvil install and keeps Workshop's as
`runvil-gateway.exe.original`. It ships separately from the Gateway and never
depends on the `gateway` crate.

- The new Gateway travels at the end of the program's own file with its
  length and SHA-256 (`payload`); the file checks itself before changing
  anything. A new Gateway is told from Workshop's own by a fixed mark in its
  file (`payload::MARK`, also in `crates/gateway/src/main.rs`).
- It finds Runvil, a folder holding `runvil-workshop.exe`, in a folder given
  on the command line (dragged onto the file; one that is not Runvil stops
  it), the folder Workshop's installer recorded in the registry (read
  only), or `%LOCALAPPDATA%\Runvil` (`find`).
- It never stops a program: a Gateway or Workshop running from that folder
  is found by opening its file for exclusive use (`running`).
- It writes the new Gateway beside the old one (reusing a matching one left
  by an earlier run), checks the copy, reads the folder again and checks for
  running programs once more, then renames with moves that never replace a
  file; a failed rename undoes the earlier ones (`swap`). It never deletes
  or overwrites a backup: an older one is kept under a dated name. Run again
  after a crash, it finishes the swap.
- Run again with a new Gateway in place, it offers to switch back (`swap::
  switch_back`, same rules: moves that never replace a file, undone on a
  failure, only a marked file removed), or to update to its own build.
- Before each swap it offers to copy the `.runvil` folder beside itself as
  `.runvil-backup-<stamp>`, without models (`runvil_copy`); `.runvil` is
  only read.
- It asks in Windows message boxes (`ask`, `window`), with no console
  window; "Retry" while the Gateway or Workshop runs. Only release builds
  show a box: the one `unsafe` call, `window/show.rs`, is the only file
  of this crate on xtask's unsafe allowlist. Test builds print each box and
  take answers from `RUNVIL_SWAP_TEST_ANSWERS`. `--yes` puts the new
  Gateway in without asking (never switching back, never copying
  `.runvil`: the copy needs its own yes) and writes the result to its
  output.

16.30 built the swap behind a command line; 16.31 added switching back, the
message boxes and the `.runvil` copy; 16.32 has `cargo xtask
swap-installer` make the one file.
