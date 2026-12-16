# gateway-llama

Layer 1 `llama.cpp` server supervision, Vulkan-to-CPU crash fallback, `--help`
flag probing, CLI argument and environment builder, `minijinja` AST chat
template validator, and digest-verified GitHub release installer for
`runvil-gateway`.

Depends only on `gateway-platform` in the workspace (zero `unsafe`, zero
`windows-sys`, zero `axum`, `hyper`, or `linkme`, and isolates `minijinja`'s
pinned `unstable_machinery` parser behind a narrow API).
