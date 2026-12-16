# Sprint 24 builds (2026-12-02): loading and unloading (feature 11)

The plan is PLAN-24-LOADING.md (its "Done" sections and review fixes).
The owner asked for the whole of feature 11 now, from the spec (2026-12-02).
24.1 (fresh test templates) and the Settings > General sketch keep their places.
- **24.2, full status: `/admin/status` answers every field, and `?model=` one model's details.**
  The `[local]` loading settings are read at start and at Apply.
- **24.3, making room: loading a model unloads the least recently used idle one when the limit is reached; a busy one is never cut off.**
  A refusal unloads nothing.
- **24.4, loading on request: with `load_on_request` on, a request naming a model that isn't loaded loads it.**
  Streamed requests get keep-alives while they wait; the first-word time limit covers the wait.
- **24.5, "would it load?": `POST /admin/validate-model` reads the model file's header and says what a load would unload.**
  Nothing is loaded; the fit on the graphics card waits for feature 13.
- **24.6, idle unload: a model unused for the idle time unloads by itself, with its conversation saved and restored at the next load.**
  Leftover saves are cleaned up at start.
- **24.7, the busy message: when several things run at once the newest shows, and the bar goes idle only when all have ended.**
  Every task ends its own message, also on failure, so Workshop's bar can't stay stuck.
- **24.8, the real-model check: with Qwen3-1.7B, all of the above worked with a real llama.cpp (106 s, passed first time).**
  Not shown directly: the model server logs no line for the restore itself (the saved file is used and removed).

Test-first lapses (recorded): 24.6's first pass checked its tests by breaking the code on purpose instead of seeing them fail first; its fixes were seen failing first.

New share kit zip with all of sprint 24 (made 2026-12-03 from commit bb722cf):
`target\share\Runvil-Gateway-Share-Kit.zip`, SHA-256
`38a10f9119a10591423da2f7b89592c54631207a6a41a4faac84c84e9f290a1a`. The copy
on Google Drive is older (2026-11-30, before 22.5's stuck-bar fix) until the
owner uploads this one as a new version of the same file.

## The rest of sprint 24 (2026-12-03 to 12-04, overnight)

- **24.1, test templates: the three realistic test templates are written fresh, not based on any model's template.**
  A first attempt still followed Qwen's and Llama's structure and was redone from a list of features only.
- **24.9 to 24.13, embeddings and rerank (feature 21): `/v1/embeddings` and `/v1/rerank` work for local and online models, with a default embedding helper.**
  Checked with real models (bge-small embeddings, bge-reranker): right widths, sensible ranking.
- **24.14 to 24.18, request clean-up (feature 15): chats to local models are checked, cleaned and made safe before the model sees them.**
  Bad requests get clear refusals; tool and reply schemas, history, control words and several answers per reply follow the spec.
- **24.19, the command queue: `/admin/status` lists queued work, and two routes cancel exactly the named command.**
- **24.20, Settings > Gateway: the screen from the approved sketch, with the Stop button.**
  It asks first, shows a red notice on a refusal, and is hidden inside Workshop.

Questions sent to the spec side: SPEC-QUESTIONS rows 86 to 89. One-off test failures recorded in KNOWN-PROBLEMS.md.
