# Plan: feature 15, "Request clean-up" (sprint 24, milestones 24.14 to 24.18)

Written 2026-12-03 by a build helper, from the spec (S-5.1 to S-5.32, C-11.2,
C-11.3), decisions 430 and 439, and this repo's code. Needs 14 (done).

Facts found: online chats already read `n` (S-5.2) and run S-5.8, S-5.10 and
the kind check (`chat/online/checks.rs`); `/v1/messages` and `/v1/responses`
already have S-5.4, S-5.5, S-5.7; local chats get none of S-5.3 to S-5.12 yet
and the body (`chat/body.rs`) passes `messages`, `tools`, `response_format`
as sent.

## Milestones

- **24.14, checks before the model sees a chat.** S-5.1 (order), S-5.3, S-5.6
  (use), S-5.8 and S-5.10 (local), S-5.9, S-5.11, S-5.12, kind_mismatch on
  local chat routes (C-11.3, S-16.5; decisions 430, 439), C-11.2 rows.
- **24.15, the body.** S-5.13 to S-5.15, S-5.17 to S-5.20, S-5.21, S-5.22.
- **24.16, control words.** S-5.23 to S-5.26.
- **24.17, several answers.** S-5.27 to S-5.30 (cancel part waits for 18).
- **24.18, other routes.** S-5.31, S-5.32 (`/v1/messages`, `/v1/responses`,
  the chat count); S-5.16 check.

## Page parts needing a sketch first (build nothing on the page)

None.

## Questions for the owner

None.

## Done: the checks before the model sees a chat (milestone 24.14)

The Gateway now checks a chat to a local model in S-5.1's order, for every caller (keyless too), before anything is loaded, switched or sent: `n` and the model first (as before), then the model's kind (a local model that is not a chat model is a 400 `kind_mismatch`, the same words as online chats, on `/v1/chat/completions`, `/v1/completions`, `/v1/responses`, `/v1/messages` and `/v1/messages/count_tokens`; C-11.3, S-16.5), S-5.3 (messages, roles, `stream`, a non-system message, a forced function's name, each with its `param`), S-5.8 (unknown content parts), S-5.9 (reply length and seed), S-5.10 (`logprobs`, `top_logprobs`), S-5.11 (several answers refused with tools, a JSON reply or a stream) and S-5.12 (tools on a template that cannot use them: a running model's reported template; else the load settings' template, else the model file's header; unknown refuses nothing). Nothing else about the body changes yet.

Files: `chat/checks.rs`, `chat/checks/template.rs` (+ `-tests`), `chat/checks-tests.rs`, `chat.rs`, `chat/{completions,responses,messages}.rs` (kind check), `chat/online.rs` and `online/checks.rs` (`unsupported` shared), `llama/template.rs` (`takes_tools`, `Template.takes_tools`), `not-yet-built.txt`, outside `tests/serving/chat_checks.rs`.

Left: S-5.1's step 6 (thinking and media checks); S-5.12 for a template file path starting with `~` (counts as unknown); milestones 24.15 to 24.18.

Proposed decisions: (1) the kind check runs right after the model is chosen, before S-5.3. (2) "mentions `tools`" in S-5.12 is a text match inside template code (so `tool_calls` and `tools` both match). (3) For a model that is not running, `extra_args`' last `--chat-template` or `--chat-template-file` wins over the entry's `chat_template`, which wins over its `chat_template_file`, as at a load.

## Done: the body sent to a local model (milestone 24.15)

The Gateway now builds a local chat's body as S-5.13 lists it, with: `max_tokens` from `max_completion_tokens`, else `max_tokens`, else the model's context, else 32,768 (S-5.14); a fixed seed adds `cache_prompt: false` and a caller's own `cache_prompt` is never sent (S-5.15); tool `parameters` and reply schemas made safe (bad `pattern`s and over-large limits removed, S-5.17) and nested objects with two or more optional keys accepting any order (tools only, S-5.18); `response_format` left out under callable tools, `schema` moved under `json_schema` (S-5.19); the model server's "failed to parse grammar" errors on a chat answered with S-5.20's message and the status's own type and code; history tidied (empty assistant turns, user turns merged unless tool-or-format, system and developer turns joined first, S-5.21); a started reply continued (S-5.22). Streamed and plain chats both get S-5.20.

Files: `chat/body.rs`, `chat/body/{schema,optional,history}.rs` (+ `-tests`), `chat/body-fields-tests.rs`, `chat/body-tests.rs`, `chat/upstream.rs` (grammar message), `chat/on_request/early.rs` (context passed to `build`), `not-yet-built.txt`, outside `tests/serving/chat_body.rs`.

Left: S-5.13's control words (S-5.23 to S-5.25), section 7's `tool_choice`, several answers (S-5.27), section 6's sampling fields; S-5.20 on `/v1/messages` and `/v1/responses` (24.18, S-5.32); milestones 24.16 to 24.18.

Proposed decisions: (1) "callable tools" in S-5.19 means a non-empty `tools` list with `tool_choice` not `"none"`, read from the request (section 7 is not built); only exactly `{"type": "text"}` stays under tools. (2) In S-5.18 an object's own optional keys and its `allOf` parts' add up. (3) S-5.20's message replaces the model server's on a chat completion only; completions and the other routes pass the server's own message. (4) A whitespace-only `reasoning_content` does not start a prefill. (5) In S-5.19 a top-level `schema` is also made safe when `json_schema` is given; `schema` takes the place of `json_schema` in key order.

## Done: 24.16 (sprint 24, feature 15: control words, S-5.23 to S-5.26)

The Gateway now gives each running local model its own control words, built once on its first chat from its file's vocabulary, its special tokens and its chat template (the reported one, else the file's); a model with none gets the fallback lists. A chat to a local model then has those words disarmed with one space after the first character: messages by role (assistant turns keep their thinking words), always-full fields, tool-call ids, names and arguments; `tool_calls` on other turns are removed. Tools whose name or exact values carry a word are dropped with a log warning, the rest disarmed, and a `tool_choice` naming a dropped tool becomes `"auto"`.

Files: `llama/words.rs`, `llama/words/{matcher,fallback,template}.rs` (+ tests), `library/gguf/vocabulary.rs` (+ tests), `library/template.rs` (`control_source`), `chat/body/words.rs` (+ tests), `chat/body.rs`, `chat/on_request/early.rs` (`words_of`), `llama/models.rs` (`Upstream.words`), `llama/template.rs` (`Template.text`), STATE-OWNERSHIP.md, `not-yet-built.txt`, outside `tests/serving/chat_words.rs`.

Left: section 7's `tool_choice` rules; the real-model check of S-5.23 and S-5.24; S-5.25 and S-5.26 only against the fake server.

Proposed decisions: (1) S-5.24 says the fallback turns `<<SYS>>` into `<< SYS>>`, but S-5.26's table lists `<<SYS>>` as one word, which gives `< <SYS>>`; the table is built (owner to settle). (2) DeepSeek's tool-output words stay in the turn-boundary list (tool-result words); only its tool-call words leave it. (3) A template delimiter counts as a vocabulary token only when it is delimiter-shaped. (4) Tools left empty after drops are sent as an empty list (section 7 not built). (5) A file that cannot be read in time gives words from the template alone, not kept.

### 24.16 review (conductor, 2026-12-04)

No bugs. Decision recorded: a template-derived word with a name or value over 200 characters (`ANY_LIMIT`) is not matched; the fallback `<function=` still disarms itself. The vocabulary set fills the word limit in no fixed order, which cannot overflow today (20,000 kept, 30,000 limit). The `<<SYS>>` spelling is SPEC-QUESTIONS row 86.

## Done: 24.17 (sprint 24, feature 15: several answers, S-5.27 to S-5.30)

The Gateway now answers a chat to a local model with `n` above 1 (not refused by S-5.11) by asking its model server once per answer, one after another, each with no `n`. Answer `i` uses S-5.28's seed (as sent, the same when random, else the 32-bit value plus `i` modulo 4294967295; a fixed seed adds `cache_prompt: false`). The reply joins each answer's first choice (`index` 0, 1, 2), with `usage` as S-5.29 says (last non-zero prompt count, completion counts added, first answer's `prompt_tokens_details`) and no `timings`. An error reply to any answer is the whole reply and no further answer is asked. The model counts one request in progress from the choice of model to the end.

Why S-5.27's shortening is not built: shortening and the "too long" handling are section 8's (feature 18) and do not exist yet, so the first answer is an ordinary request and later answers send the same conversation. Cancelling and the replies-in-progress list (S-5.30) wait on feature 18 too, so S-5.27 and S-5.30 stay in not-yet-built.txt as partly built; S-5.28 and S-5.29 are removed.

Files: `chat/several.rs` (+ `several-tests.rs`), `chat.rs` (`answer` calls it), `chat/body.rs` (`whole`, shared seed reading), `not-yet-built.txt`, outside `tests/serving/chat_several.rs`.

Proposed decisions: (1) An answer whose reply is not a successful chat reply with `choices` is passed on as the whole reply. (2) A reply body over 64 MiB, or cut off, is a 502 transport error naming the model server.

## Done: 24.18 (sprint 24, feature 15: other routes, S-5.31, S-5.32, S-5.16)

The Gateway now cleans up Anthropic Messages, their token count and Responses requests to a local model as a chat's is, after S-5.4's and S-5.5's checks. The body is built from the route's own public fields (the Gateway's fields and llama-server's extras go); tool schemas (`input_schema`, or a Responses tool's `parameters`) and a Responses `text.format.schema` are made safe, tool schemas also taking S-5.18; empty assistant turns are removed and user turns merged unless tools, tool history or a JSON reply are in play; the model's control words are disarmed in `system`, `instructions`, text, tool-use and tool-result blocks, calls, outputs and thinking, and tools carrying them dropped, a `tool_choice` naming one becoming `auto` (Anthropic: `{"type": "auto"}`). A grammar error on either route gets S-5.20's message in the route's own error shape. Key order is kept (S-5.16, tested inside). The chat count already had S-5.8 and S-4.5's clean-up. Other routes stay as S-5.31 says.

Files: `chat/body/clean.rs` (+ `-tests`), `chat/body/history.rs` (`tidy_items`), `chat/body/words.rs` (tools without `function`, helpers shared), `chat/body.rs`, `chat/on_request/early.rs`, `chat/upstream.rs` (`is_chat`), `not-yet-built.txt` (S-5.32 removed; S-5.31 left for section 14's pictures), outside `tests/serving/chat_clean.rs`.

Left: `/v1/messages` pictures (feature 19); real-model check of these routes.

Proposed decisions: (1) The public field lists are the two formats' documented fields (no llama-server extras such as `top_k` on Responses). (2) System and developer items are not joined on these routes (their parts are `input_text`, not `text`). (3) "Tool-or-format" for merging users: tools offered, tool-use or tool-result history, or a JSON reply. (4) A Responses structured-reply schema is made safe but kept under tools (S-5.19's removal is not applied). (5) A tool left with none after drops is sent as an empty list.
