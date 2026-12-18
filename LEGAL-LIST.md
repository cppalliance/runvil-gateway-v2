# Items for the later legal check (R-94), kept on the code side

R-94 (REQUIREMENTS.md in the spec) is the owner's list for the later legal
check. Sessions never edit the spec, so new items are listed here first and
the owner asks the spec side to copy them into R-94 (SPEC-QUESTIONS.md row
45). Newest last.

| # | Item | Source and terms | Recorded |
|---|---|---|---|
| 1 | OpenAI logo (Blossom), web/src/icons/providers/openai.svg | openai.com/brand (official file); OpenAI Marks usage terms on that page: only where it relates to OpenAI services, no added colours or changes, prescribed clear space, no implied endorsement; revocable | 2026-11-26 |
| 2 | OpenRouter logo (glyph, Cloud), web/src/icons/providers/openrouter.svg | openrouter.ai/brand (official file); no stretching, recolouring or remixing | 2026-11-26 |
| 3 | Mistral AI logo (icon, white), web/src/icons/providers/mistral.svg | Simple Icons `mistralai`, CC0-1.0; Mistral brand page mistral.ai/brand: partners and collaborators welcome; no recolouring, distortion, frames or coloured backgrounds; clear space; shown on the page's dark tile with a thin border (the mock's style): the legal check should confirm this meets "no frames, no coloured backgrounds" | 2026-11-26 |
| 4 | ElevenLabs logo (symbol, white), web/src/icons/providers/elevenlabs.svg | elevenlabs.io/brand (official file); black or white; clear space 3x the symbol's height | 2026-11-26 |
| 5 | Deepgram logo (lettermark, white), web/src/icons/providers/deepgram.svg | design.dx.deepgram.com (official file); deepgram.com/company/newsroom: black or white only | 2026-11-26 |
| 6 | Soniox logo (icon), web/src/icons/providers/soniox.svg | soniox.com/brand (official file); always with a corner radius; monochrome preferred | 2026-11-26 |
| 7 | Baidu logo, web/src/icons/providers/baidu.svg | Simple Icons `baidu`, CC0-1.0; no Baidu brand guidelines found; trademark permission unconfirmed | 2026-11-26 |
| 8 | The speech runtime, fetched at run time (dictation, S-23.4): whisper.cpp release b4938, built by the old Gateway's release workflow and published at github.com/cppalliance/runvil-gateway/releases (`whisper-lib-b4938`) | whisper.cpp is MIT; the CUDA builds also carry NVIDIA's own CUDA runtime library files under NVIDIA's license, as llama.cpp's CUDA builds already do (S-13.17) | 2026-11-29 |
| 9 | The voice-activity model `ggml-silero-v6.2.0.bin` (huggingface.co/ggml-org/whisper-vad) and the recommended speech models `ggml-base.en.bin`, `ggml-small.en.bin` (huggingface.co/ggerganov/whisper.cpp), fetched at run time | Silero VAD is MIT; OpenAI's Whisper models are MIT (as converted by whisper.cpp) | 2026-11-29 |
| 10 | `/var/lib/ollama/.ollama/models` (scanned read-only for Ollama models, S-19.11) | Flag in SPEC.md S-19.11: only source is Studio (for the later legal check) | 2026-12-17 |
