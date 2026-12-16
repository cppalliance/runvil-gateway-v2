# Plan 24.19 (sprint 24, feature 18 part): the command queue's cancel routes

S-18.36, C-8.5. Order item 5 of ROADMAP-ORDER.md "Sprint 24".

## Done: 24.19

What the Gateway now does:
- `queue` in `GET /admin/status` is real: every running download job (from the
  download routes), a running or waiting apply and the start-up speech load.
  `active` is the running command that started last; `pending` the rest,
  oldest first (a waiting apply moves to the end when it starts).
- `POST /admin/queue/cancel` cancels `active`; `POST /admin/queue/cancel-pending`
  with `{"index": n}` cancels `pending[n]`. Answer `{"cancelled": bool}`; a body
  without a whole-number `index` is 400 `malformed_request`; keyless 401.
- A download is cancelled as `DELETE /admin/downloads/{id}` (false once past
  its commit point); an apply is cancelled only before its last step (as a
  revert does); the speech load shows but answers `false` (SPEC-QUESTIONS row 89).

Files: `progress/queue.rs` (the registry, owned by `progress`, inside `Progress`),
`progress/queue/routes.rs` (the routes), `downloads.rs` and `downloads/job.rs`
(`cancel_running`, a slot per job), `settings/apply/routes.rs`, `speech/load.rs`,
`progress/status.rs`. STATE-OWNERSHIP.md's `progress` row now covers the queue.
Tests: `progress/queue-tests.rs`, `progress/queue/routes-tests.rs`,
`gateway-conformance/tests/downloads/queue.rs`.

Left: nothing for later features. Names: a job's `source`; an apply
`applying settings`; the speech load `Getting <runtime>`.
