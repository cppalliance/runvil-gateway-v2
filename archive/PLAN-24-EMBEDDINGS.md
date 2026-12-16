# Plan: feature 21, "Embeddings and rerank" (sprint 24, milestones 24.9 to 24.13)

Written 2026-12-03 by a build helper, from the spec (S-15.31 to S-15.45, S-10.13,
S-16.4, S-16.5, C-15.1, C-15.2, C-11.3) and this repo's code. Needs 11 (done in
24.2 to 24.8) and 12 (done).

Facts found: `--embeddings` and `--reranking` are not yet added to the model
server's command line; the request-slot wait (S-8.12) is not built, so
embeddings count as in progress but do not queue; local chat routes do not check
kind (decisions 430 and 439 keep that with feature 15).

## Milestones

- **24.9, embeddings for configured models.** S-15.31, S-15.32 (without the
  default helper), S-15.33, S-15.35, S-15.38, S-16.4/16.5 (embeddings), C-15.1,
  C-11.3 (embeddings only). `POST /v1/embeddings`: input checks, model choice,
  `--embeddings`, `dimensions` check, `kind_mismatch` for local and online
  models. Files: `chat/embeddings.rs`, `chat/embeddings/routes.rs`, `llama/`
  command code, `chat/online/checks.rs`. Outside tests: embeddings file plus
  routes, access, docs.
- **24.10, default helper.** S-15.34 (truncate retry), S-15.36, S-15.37,
  S-10.13, S-10.11, S-9.21, `GET /admin/embedding-model`, `/resolve`,
  `POST /admin/embedding-model/unload` (S-15.40 to S-15.42), idle unload.
- **24.11, choosing the model.** S-15.39, S-2.7's `force`, S-2.9's helper
  removal, settings checks.
- **24.12, rerank.** S-15.43, S-15.44, S-16.5 (rerank), C-15.2, C-11.3.
- **24.13, real-model check (runs alone, only when the conductor says).**
  bge-small-en-v1.5 F16 (about 70 MB) plus a small reranker, temp folder, at most 3 GB.

## Page parts needing a sketch first (build nothing on the page)

- The embedding model and device controls (Settings > Local).
- An "Unload embedding helper" button.

## Questions for the owner

None now (local chat kind checks stay with feature 15).

## Done: embeddings for configured models (milestone 24.9)

The Gateway now answers `POST /v1/embeddings` (key or cookie; a read key may call it, E-1.18): the input is checked first (S-15.31), the model chosen as S-15.32 says without the default helper, an embedding model starts with `--embeddings` before `extra_args` (S-15.33), `truncate` and `dimensions` stay out of the request and `dimensions` must match the first vector's width (S-15.35), and a local or online model of another kind is a 400 `kind_mismatch` (C-11.3, S-16.5). Online `openai` connections pass it on.

Files: `chat/embeddings.rs`, `chat/embeddings/{input,routes}.rs`, `chat/online/checks.rs`, `llama/options.rs` (`Inputs::embedding`), `llama/load.rs`, `llama/models/found.rs` (`listed_kind`), the fakes (embeddings replies), `not-yet-built.txt`, `docs/` and the page's generated types.

Left: S-15.34 (truncate retry), S-15.36/37 (default helper), the request slot (S-8.12), admin routes, S-15.39, rerank.

### 24.9 review fixes

- Outside tests: the online embeddings test asserts the provider's own key in its own header, no Gateway key in any header or the body, and the upstream model name; a `read` key may call `/v1/embeddings` (in the scopes test, beside its admin refusals); a not-loaded model whose entry says `kind = "classifier"` is a `kind_mismatch` outside and inside, nothing loaded or sent.
- `e1_18_scope` lists the model-request routes by name (`MODEL_REQUESTS`), not every `POST /v1/*`.
- The width check stays on a 200 only: S-15.35 says "the answer is 200" (a test shows a 201 passes unchecked). A body that breaks or stalls while it is read is cut off with nothing added, as a plain reply is (S-8.6), not turned into a 502 (test `s8_6_...`).
- Tidy: `chat_kind` wrapper gone, the unused `/embeddings` alias gone from the fake llama-server, the fakes share `embedding_items`, the fake provider's header comment fixed.

## Done: 24.10 (milestone 24.10)

The default embedding helper (feature 21). The Gateway now picks the embedding model as S-15.32 says: a `model` naming the embedding model (its name, its GGUF repo or `<GGUF repo>:<QUANT>`, any case) when no model has exactly that name, a local model known not to make embeddings (S-9.16, its header or its entry's `kind`; it is not loaded), and a request with no model and no loaded embedding model while the Gateway knows no single model that may make them, are all answered by the default embedding model: a configured model of exactly its name, else the helper. The helper is a local model the Gateway adds on first need: name = the setting's name (default `unsloth/bge-small-en-v1.5`), `source` = `<GGUF repo>:<QUANT>` (F16 unless the name says), kind embedding, started with `--embeddings --n-gpu-layers <n> --fit off` (n from `[local] embedding_device`: `gpu` -1, `cpu` 0, `auto` -1 when a card the model server lists has 1 GiB free or is an Apple chip, decided when added). It loads at the first request whatever `load_on_request` says, requests arriving together share one helper and one load, it takes no room (never counted, never evicted, never named in `would_unload`, never refused for room), idle unload and S-10.18's save treat it as any model, and its load takes only a save of its own (S-10.19). S-15.34: with `truncate` not false, a 400 or 500 whose message holds llama-server's three "too large" texts makes the Gateway cut each text item (ASCII shortcut, `/tokenize` with and without special tokens, remembered across retries) and send again, at most twice, with the smallest limit seen; nothing cut or a failed tokenize gives the refusal as it came. New routes (key or cookie): `GET /admin/embedding-model` (S-15.40), `GET /admin/embedding-model/resolve?model=` (S-15.41), `POST /admin/embedding-model/unload` (S-15.42; admin scope).

Files: `chat/embeddings/{pick,helper,retry}.rs` (+ `-tests`), `llama/helper.rs` and `llama/helper/routes.rs` (+ examples), `llama/loads/helper.rs`, `llama/models/helper.rs`, `llama/models/room.rs`, `llama/loads/{room,saves}.rs`, `llama/load.rs`, `llama/options.rs`, `library.rs`, `settings/loading.rs`, `system.rs`, `startup/services.rs`, `chat/count.rs`, `STATE-OWNERSHIP.md`, `not-yet-built.txt`, generated docs and page types; outside `tests/serving/helper.rs` (new; `setup.rs` gained `hosted`, `hf_requests`).

Decisions (the conductor's calls): (1) the helper is an in-memory entry of the existing model list, never written to any settings file; `STATE-OWNERSHIP.md`'s `models` and `loads` rows say who adds it. (2) The helper saves like any model before an idle unload (S-10.14 "unloaded the same way", S-10.18 gives no exception; an embedding server with an empty `GET /slots` saves nothing); its load restores only a save of its own (S-10.19) and leaves another model's where it is. (3) `[local] embedding_device` is read into `Loading` with the other loading keys.

Proposed decisions: the helper's entry has `kind = "embedding"` (so it counts as an embedding model before its file is read); `[local] embedding_model` is read at start only (an applied change of it, or of the device, taking the helper off the list is S-15.39, milestone 24.11, as is S-10.13's 503); `GET /admin/embedding-model/resolve` asks Hugging Face with no token and takes 60 s at most, falling back to a version already on the computer (models folder or Hugging Face cache) when the list cannot be had; the helper's own unload route does not delete the kept save (S-10.20 names the unload routes of S-10.8); an apply that adds a configured model of the helper's name takes the helper's list entry's place.

Left: S-15.39 and the apply that replaces the helper (24.11), rerank (24.12), the request slot and request id (S-8.12, S-8.17), a real-model check (24.13). Page: the embedding model and device controls and an "Unload embedding helper" button need a sketch first.

### 24.10 review fixes

- S-15.32 "knows exactly one model": the helper is not a known model, so the answer never depends on whether it was added earlier (`only_known` in `pick.rs`; test with one configured embedding model not loaded, a request naming the default, then a request with no model: still the configured one).
- The helper's restore is tested through the real wiring (`Loader::restore_and_record` with the helper mark; the test fails if the argument is wrong). The test-only wrappers `restore_at_load` and `restore_helper_at_load` are gone; tests call `restore` directly.
- S-15.41: `model` comes back exactly as given (spaces kept); the on-disk fallback gives each file's path in the repo (below the repo's folder, or below the cache's `snapshots/<revision>/`), not its bare name.
- Tidy: the redundant guard in `retry.rs` is gone (`ok()` in the helper routes stays: axum's `Json` is not enabled in this build). `STATE-OWNERSHIP.md`'s `library` row says who writes the helper's entry.
- Decisions: (a) the helper is not a "known model" for S-15.32's "exactly one model"; (b) the save sentence in the Done note above is corrected to: the helper saves like any model (S-10.14 "unloaded the same way", S-10.18 gives no exception) and its load restores only a save of its own (S-10.19); (c) the helper's own unload route keeps the kept save (S-10.20 names only S-10.8's routes); (d) resolve uses no token for now, so a private repo answers "not found" (on LATER.md).

## Done: 24.11 (milestone 24.11)

Choosing the embedding model (feature 21). `[local] embedding_model` must be 1 to 512 characters without control characters and `org/repo` or `org/repo:QUANT` (S-15.39 step 1, a problem of S-2.4 at staging and at start-up; the same check serves `/admin/embedding-model/resolve`). `PUT /admin/config` now reads `force`: unless it is true, a staged change of `embedding_model` to a name other than the default is verified before anything is staged (step 2): a name whose repo does not say GGUF needs an embedding tag on its Hugging Face page (S-9.18's reading), and the files must be found as `/resolve` finds them; else 422 `embedding_model_unverified` (the spec's message, or `/resolve`'s `error`). `embedding_model` now takes effect at apply (S-15.37): an apply that changes the model, its download or `embedding_device` takes the helper off the model list and unloads it with force; a configured entry of the helper's name makes it an ordinary model. A request still holding a replaced helper that would start it again gets 503 `model_busy` (S-10.13); a new request waits for the old helper to go, then adds a new one.

Files: `settings/stage/routes/embedding.rs` (new), `settings/stage/routes.rs`, `settings/values.rs`, `settings/keys/sections.rs`, `settings/live.rs`, `settings/apply/{effects,routes}.rs`, `llama/helper.rs` (`name_problem`), `llama/helper/routes.rs`, `llama/loads/helper.rs` (`apply_embedding`, `unload_replaced_helper`), `llama/models/helper.rs` (`drop_helper`, `unmark_helper`), `library.rs` (`remove_helper`), `chat/embeddings.rs` and `chat/embeddings/helper.rs`, `STATE-OWNERSHIP.md`, `not-yet-built.txt` (S-10.13, S-15.37, S-15.39 done; S-2.7 and S-2.9 lines shortened), generated `docs/config.schema.json` (`embedding_model` applies `apply`, minLength 1); tests `settings/embedding-tests.rs`, `settings/live-tests.rs`, `chat/embeddings/helper-tests.rs`, outside `tests/serving/choose.rs`.

Decisions (the conductor's calls): only `PUT /admin/config` verifies (S-15.39 names the staging request's `force`, which only that route reads); the section and resource routes do not. A dry run verifies too. "Changes" means differs from the staged value, else the file's, so a round trip asks Hugging Face nothing. Verification asks with no token (as `/resolve` does) and may take 60 s. A new request arriving while a same-named helper is still being replaced waits for it to go (instead of a 503); S-10.13's 503 is for a request that already held it.

Left: the library's hidden repos (S-19.5) still read the embedding model at start; rerank (24.12); real-model check (24.13). Page: the embedding model and device controls and the "Unload embedding helper" button need a sketch first.

### 24.11 review fixes

- The 503 for a replaced helper (and the wait for it to go) applies to helper names only (`Models::is_replaced`); a removed configured model answers as before.
- The wait in `helper::name` ends at the request's first-word limit (S-8.5) with the 504 `first_token_timeout`; the clock now starts at the top of the embeddings request and is shared with the helper's load.
- Only `PUT /admin/config` verifies a chosen model (S-15.39 ties `force` to that staging request); verifying uses no Hugging Face token, so a private repo needs `force` (on LATER.md with the resolve line).
- `LENGTH` and `SHAPE` in `llama/helper.rs` are private.

## Done: 24.12 (sprint 24, feature 21: rerank)

The Gateway now answers `POST /v1/rerank` (key or cookie; a read key may call it, E-1.18): the body is checked first (`model`, `query` not empty after trimming, `documents` a non-empty list of texts, `top_n` a whole number from 0, none of the four named twice), the model is chosen as on embeddings, a local or online model that is not a classifier is a 400 `kind_mismatch`, a local classifier is started with `--reranking` after the Gateway's options and before `extra_args` unless `extra_args` hold `--rerank` or `--reranking` (S-15.44), and the request goes to the model server's or the provider's `/rerank` as it came. The answer's results must each hold `index` and `relevance_score` (else 502 `upstream_protocol`) and its `model` is the name the request used.

Files: `chat/rerank.rs`, `chat/rerank/{input,routes}.rs`, `chat/embeddings.rs` (`kind_mismatch`, `whole`, `rebuilt` shared), `chat/online/checks.rs`, `llama/options.rs` (`Inputs::rerank`), `llama/load.rs`, the fakes (`rerank.rs`, a rerank route on both), conformance `serving/rerank.rs`, `online/routes.rs`, `not-yet-built.txt`, `docs/` and the page's generated types, `web/tests/try-it-guard.test.ts` (one line).

A model is a classifier only when its entry says `kind = "classifier"` (S-15.43, S-15.44); a file cannot make it one, so a model of unknown kind gets `kind_mismatch` on rerank.

Left: the request slot (S-8.12, S-8.15) and request id (S-8.17); a real-model check (24.13). Page: nothing.

## Done: 24.13 (sprint 24, feature 21: real-model check)

New test-only file `crates/gateway-conformance/tests/models/real_embeddings.rs` (module `real::embeddings`; run alone with `cargo nextest run --locked --all-features --profile real -E 'test(/real::embeddings::/)'`, needs `RUNVIL_GATEWAY_TEST_LLAMA_SERVER`, `_EMBED_GGUF`, `_RERANK_GGUF`, else passes quietly). Fetched by hand into one new `%TEMP%\rgw-real2413`, each file matching its published SHA-256: llama.cpp b12503 Vulkan zip (38,603,975 bytes), `CompendiumLabs/bge-small-en-v1.5-gguf` F16 (67,308,128), `gpustack/bge-reranker-v2-m3-GGUF` Q4_K_M (438,376,864); about 0.54 GB. Folder deleted, checked gone, no `rgw-*` left.

Result: passed (second run; first failed only on a wrong test expectation, see below), 12 s. Configured embedding model: 384-wide vectors in order, "cat/kitten" closer (0.77) than "tax" (0.40), `dimensions` 384 accepted, 100 refused 400 `unsupported_parameter`, base64 string of the right length. Default helper (its file copied into the home's models folder, Hugging Face off): found by the on-disk fallback, answered in 1.6 s, same vectors as the configured copy (cosine 1.0000), `/admin/embedding-model` shows loaded. Rerank: Paris document first, scores descending, `top_n` 1 respected; rerank to the embedding model is 400 `kind_mismatch`.

Found: embeddings naming the classifier is answered by the default helper (200, model = helper's name), as 24.10 and S-15.32 say, not `kind_mismatch`; the 24.9 review note ("a classifier entry is a `kind_mismatch`") no longer holds. The test asserts the 24.10 behaviour. Please confirm that is intended.

Conductor (2026-12-03): embeddings naming a local non-embedding model get the default helper, not kind_mismatch: S-15.32 says so explicitly ("so the answer always comes from an embedding model, as C-15.1 asks"); C-11.3's general kind_mismatch still applies to rerank and to online models.
