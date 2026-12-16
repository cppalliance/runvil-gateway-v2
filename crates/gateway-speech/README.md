# gateway-speech

Layer 1 live speech-to-text transcription and transport-agnostic OpenAI Realtime
session engine for `runvil-gateway`, depending only on `gateway-platform` in the
workspace and exposing a single flat root facade (`SpeechError`):

- Dynamic `libloading` binding to `whisper.cpp` (b4938) and Silero voice-activity
  detection, sealed inside private FFI modules (`whisper`).
- 24 kHz PCM16 Base64 decoding and 16 kHz resampling (`audio`), VAD speech
  endpointing (`segment`), two-thread worker pool (`engine`), and rolling
  take/live-prefix/agreement/finalization engine (`take`, `backend`).
- Transport-agnostic OpenAI Realtime transcription session state machine with
  `tokio::sync::Notify` completion wake-ups (`Runtime`, `StartedRuntime`,
  `RuntimeConfig`, `Lease`, `SessionRegistry`, `SessionRegistration`,
  `RealtimeSession`, `ClientEvent`, `SessionConfig`, `ServerEvent`,
  `CloseReason`).
