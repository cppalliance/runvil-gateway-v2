# Rules for `gateway-speech`

- Dynamic `whisper.cpp` FFI calls stay quarantined to `src/whisper.rs`, `src/whisper/context.rs`, and `src/whisper/raw.rs` (matching `xtask`'s `UNSAFE_ALLOWED`), with every `unsafe` block documenting its pointer, thread, and lifetime invariants (`// SAFETY:`).
- Never unload or drop the `libloading::Library` handle while any `whisper_context` or `whisper_state` created from it is alive.
- Fast unit tests use deterministic stand-ins only: never open a real microphone, play audio, or download runtime/model files outside `real` profile tests.
