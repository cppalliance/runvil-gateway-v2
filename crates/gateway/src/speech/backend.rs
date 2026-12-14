//! The whisper back end (S-23.2, S-23.3, S-23.7): the decoders the speech
//! workers ([`crate::speech::engine`]) run, one per role, on the binding
//! ([`crate::speech::whisper`]), and the Silero detector. Ported from
//! Vinnie's `stt/backend-whisper` (spec R-95).
//!
//! An interim-only profile (S-23.3; the owner's answer to PLAN-32.md
//! question 1) loads the interim model's file a second time for the final
//! role, so a whisper runtime always has both workers.
//!
//! Each decoder is built on its worker's thread: it reads the model file
//! once (showing its percent in the progress summary while the load holds
//! it), loads it, and runs one discarded pass before it is ready.

use crate::speech::engine::DecodeMode;
use crate::speech::engine::DecodeOutput;
use crate::speech::engine::DecodeRequest;
use crate::speech::engine::Decoder;
use crate::speech::engine::EnginePolicy;
use crate::speech::engine::ModelFactory;
use crate::speech::engine::TranscribeError;
use crate::speech::whisper::FullParams;
use crate::speech::whisper::SamplingStrategy;
use crate::speech::whisper::WhisperContext;
use crate::speech::whisper::WhisperError;
use crate::speech::whisper::WhisperLibrary;
use crate::speech::whisper::WhisperState;
use gateway_platform::Voice;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
/// How much of a model file is read at once while warming it.
const PREWARM_CHUNK: usize = 4 * 1024 * 1024;

/// The runtime's library, the speech models' files, the interim window and
/// the load's progress.
#[derive(Debug, Clone)]
pub(crate) struct WhisperConfig {
    library: PathBuf,
    interim_model: PathBuf,
    final_model: Option<PathBuf>,
    /// `[stt] window_seconds`, which sizes the interim passes.
    window_seconds: u64,
    /// The load's progress entry, held weakly: a decoder still loading after the
    /// load gave up (its start-up limit) writes nothing.
    progress: Option<Voice>,
}

impl WhisperConfig {
    /// The library at `library`, the interim model, the final model (none:
    /// the interim model's file again), the window, and the progress
    /// summary while the load holds it.
    pub(crate) fn new(
        library: PathBuf,
        interim_model: PathBuf,
        final_model: Option<PathBuf>,
        window_seconds: u64,
        progress: Option<Voice>,
    ) -> Self {
        Self {
            library,
            interim_model,
            final_model,
            window_seconds,
            progress,
        }
    }

    /// The model file `mode`'s worker loads (S-23.3).
    fn model(&self, mode: DecodeMode) -> &Path {
        match (mode, &self.final_model) {
            (DecodeMode::Final, Some(path)) => path,
            _ => &self.interim_model,
        }
    }

    /// The load's progress entry while the load still holds it.
    fn voice(&self) -> Option<&Voice> {
        self.progress.as_ref()
    }
}

/// Makes the whisper decoders, once the library has opened.
#[derive(Debug)]
pub(crate) struct WhisperModelFactory {
    config: WhisperConfig,
    library: WhisperLibrary,
}

impl WhisperModelFactory {
    /// Checks the model files are there, opens the library and sends its
    /// log lines to the Gateway's log.
    ///
    /// # Errors
    /// [`TranscribeError::LoadModel`] naming a missing model file, or
    /// [`TranscribeError::InitializeBackend`] when the library is refused.
    pub(crate) fn new(config: WhisperConfig) -> Result<Self, TranscribeError> {
        for mode in [DecodeMode::Interim, DecodeMode::Final] {
            require_model_file(config.model(mode))?;
        }
        let library =
            WhisperLibrary::load(&config.library).map_err(TranscribeError::initialize_backend)?;
        library.set_log_callback();
        Ok(Self { config, library })
    }

    /// The opened library, which also runs the Silero detector and says
    /// whether it uses a graphics card.
    pub(crate) fn library(&self) -> &WhisperLibrary {
        &self.library
    }
}

impl ModelFactory for WhisperModelFactory {
    fn create(&self, mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError> {
        let cores = available_cores();
        let profile = match mode {
            DecodeMode::Interim => RoleProfile::interim(self.config.window_seconds, cores),
            DecodeMode::Final => RoleProfile::final_pass(cores),
        };
        let path = self.config.model(mode);
        let mut decoder =
            WhisperDecoder::load(&self.library, path, mode, profile, self.config.voice())?;
        decoder
            .warm_up()
            .map_err(|source| load_model_error(path, source))?;
        Ok(Box::new(decoder))
    }
}

/// One loaded speech model and its decoding state.
#[derive(Debug)]
struct WhisperDecoder {
    context: WhisperContext,
    state: WhisperState,
    profile: RoleProfile,
    /// Whether this role has already warned that the vocabulary was cut:
    /// once per loaded runtime and role, not on every pass (S-23.2).
    vocabulary_warned: bool,
}

impl WhisperDecoder {
    fn load(
        library: &WhisperLibrary,
        path: &Path,
        mode: DecodeMode,
        profile: RoleProfile,
        progress: Option<&Voice>,
    ) -> Result<Self, TranscribeError> {
        prewarm(path, mode, progress)?;
        say(
            progress,
            format!("Starting the {} speech model", role(mode)),
        );
        let context =
            WhisperContext::new(library, path).map_err(|source| load_model_error(path, source))?;
        let state = context
            .create_state()
            .map_err(|source| load_model_error(path, source))?;
        Ok(Self {
            context,
            state,
            profile,
            vocabulary_warned: false,
        })
    }
}

impl Decoder for WhisperDecoder {
    fn decode(&mut self, request: DecodeRequest) -> Result<DecodeOutput, TranscribeError> {
        let final_pass = request.mode() == DecodeMode::Final;
        if final_pass
            && (request.samples().len() < EnginePolicy::MIN_WINDOW_SAMPLES
                || EnginePolicy::is_silence(request.samples()))
        {
            return Ok(DecodeOutput::default());
        }
        let prompt = if final_pass {
            let glossary = fit_glossary(
                &self.context,
                request.guidance(),
                GLOSSARY_TOKEN_BUDGET,
                &mut self.vocabulary_warned,
            );
            Some(final_prompt(
                &self.context,
                glossary.as_deref(),
                request.finalized(),
            ))
        } else {
            interim_prompt(
                &self.context,
                request.guidance(),
                &mut self.vocabulary_warned,
            )
        };
        let text = transcribe_blocking(
            &mut self.state,
            request.samples(),
            prompt.as_deref(),
            &self.profile,
            request.cancellation(),
        )?;
        let word_ends = if self.profile.token_timestamps {
            pass_word_ends(&self.state, request.samples().len())
                .map_err(TranscribeError::inference)?
        } else {
            Vec::new()
        };
        let text = guard_role(request.mode(), text, || token_stats(&self.state))
            .map_err(TranscribeError::inference)?;
        // A guard that drops or collapses words leaves the ends unmatched,
        // and the output then drops them.
        Ok(DecodeOutput::with_word_ends(text, word_ends))
    }
}

/// `text` from a pass in `mode`: a final pass keeps it without reading
/// `stats`; an interim pass goes through the guard.
fn guard_role(
    mode: DecodeMode,
    text: String,
    stats: impl FnOnce() -> Result<TokenStats, WhisperError>,
) -> Result<String, WhisperError> {
    if mode == DecodeMode::Final {
        return Ok(text);
    }
    Ok(guard_interim(&text, stats()?))
}

/// The token stats of `state`'s latest pass.
fn token_stats(state: &WhisperState) -> Result<TokenStats, WhisperError> {
    let mut segments = Vec::new();
    for segment in 0..state.segment_count() {
        let tokens = (0..state.token_count(segment)?)
            .map(|token| state.token_probability(segment, token))
            .collect::<Result<Vec<_>, _>>()?;
        segments.push((state.segment_no_speech_probability(segment)?, tokens));
    }
    Ok(TokenStats::from_segments(segments))
}

fn require_model_file(path: &Path) -> Result<(), TranscribeError> {
    let metadata = std::fs::metadata(path).map_err(|source| load_model_error(path, source))?;
    if metadata.is_file() {
        Ok(())
    } else {
        Err(load_model_error(
            path,
            std::io::Error::other("the model path is not a file"),
        ))
    }
}

fn load_model_error(
    path: &Path,
    source: impl std::error::Error + Send + Sync + 'static,
) -> TranscribeError {
    TranscribeError::load_model(path.to_path_buf(), source)
}

/// `mode` in the words of the Profiles page (the owner's approved sketch).
fn role(mode: DecodeMode) -> &'static str {
    match mode {
        DecodeMode::Interim => "fast",
        DecodeMode::Final => "accurate",
    }
}

/// Shows `text` as the load's text in `progress`, if any.
fn say(progress: Option<&Voice>, text: String) {
    if let Some(progress) = progress {
        progress.say(text);
    }
}

/// Reads the model file once so the system has it cached before whisper
/// loads it, showing the percent read in `progress` at each whole percent.
fn prewarm(path: &Path, mode: DecodeMode, progress: Option<&Voice>) -> Result<(), TranscribeError> {
    let total = std::fs::metadata(path)
        .map_err(|source| load_model_error(path, source))?
        .len();
    let mut file = std::fs::File::open(path).map_err(|source| load_model_error(path, source))?;
    let mut buffer = vec![0u8; PREWARM_CHUNK];
    let mut done = 0u64;
    let mut last_percent = None;
    say(progress, format!("Reading the {} speech model", role(mode)));
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|source| load_model_error(path, source))?;
        if read == 0 {
            break;
        }
        done = done.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        if let Some(percent) = done.saturating_mul(100).checked_div(total) {
            let percent = percent.min(100);
            if last_percent != Some(percent) {
                last_percent = Some(percent);
                say(
                    progress,
                    format!("Reading the {} speech model ({percent}%)", role(mode)),
                );
            }
        }
    }
    Ok(())
}

/// Runs one whisper pass, which `cancellation` ends early once it reads
/// true. whisper first reads the flag after an encoder pass, which takes
/// seconds on the processor build, so a pass already cancelled when its
/// worker takes it fails before whisper starts.
fn transcribe_blocking(
    state: &mut WhisperState,
    samples: &[f32],
    prompt: Option<&str>,
    profile: &RoleProfile,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<String, TranscribeError> {
    if cancellation.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(TranscribeError::inference(std::io::Error::other(
            "decode cancelled before whisper started: its cancellation flag is set",
        )));
    }
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params
        .set_language("en")
        .map_err(TranscribeError::inference)?;
    params.set_translate(false);
    params.set_no_context(true);
    params.set_no_timestamps(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    profile.apply(&mut params, samples.len());
    if let Some(flag) = cancellation {
        params.set_abort_flag(Arc::clone(flag));
    }
    if let Some(prompt) = prompt {
        let prompt = sanitize_prompt(prompt);
        if !prompt.is_empty() {
            params
                .set_initial_prompt(&prompt)
                .map_err(TranscribeError::inference)?;
        }
    }
    state
        .full(&params, samples)
        .map_err(TranscribeError::inference)?;
    let mut text = String::new();
    for segment in 0..state.segment_count() {
        text.push_str(
            &state
                .segment_text(segment)
                .map_err(TranscribeError::inference)?,
        );
    }
    Ok(text.trim().to_owned())
}

/// A pass above this no-speech probability may have decoded silence.
const NO_SPEECH_THRESHOLD: f32 = 0.6;
/// A pass below this mean token log-probability is a low-confidence guess.
const LOG_PROBABILITY_THRESHOLD: f32 = -1.0;
/// Copies of one run of words in a row that mark a decoder loop; people
/// repeat a word or short phrase up to three times, as in "no no no".
const LOOP_COPIES: usize = 4;

/// What whisper reported about one interim pass's tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TokenStats {
    /// The highest no-speech probability of the pass's segments; `None`
    /// when whisper reported none.
    pub(crate) no_speech: Option<f32>,
    /// The mean natural log of the pass's token probabilities; `None` for a
    /// pass without tokens.
    pub(crate) mean_log_probability: Option<f32>,
}

impl TokenStats {
    /// The stats of a pass's segments, each given as its no-speech
    /// probability and its token probabilities: the highest no-speech
    /// probability, and the mean log-probability over every token.
    pub(crate) fn from_segments<T>(segments: impl IntoIterator<Item = (f32, T)>) -> Self
    where
        T: IntoIterator<Item = f32>,
    {
        let mut no_speech = None;
        let mut probabilities = Vec::new();
        for (segment_no_speech, tokens) in segments {
            no_speech = Some(no_speech.map_or(segment_no_speech, |highest: f32| {
                highest.max(segment_no_speech)
            }));
            probabilities.extend(tokens);
        }
        Self {
            no_speech,
            mean_log_probability: mean_log_probability(probabilities),
        }
    }

    /// Whether the pass is a low-confidence guess over likely silence.
    fn vetoes(self) -> bool {
        let Some(mean) = self.mean_log_probability else {
            return false;
        };
        mean < LOG_PROBABILITY_THRESHOLD
            && self
                .no_speech
                .is_none_or(|no_speech| no_speech > NO_SPEECH_THRESHOLD)
    }
}

/// The mean natural log of `probabilities`; `None` when there are none.
fn mean_log_probability(probabilities: impl IntoIterator<Item = f32>) -> Option<f32> {
    let (sum, count) = probabilities
        .into_iter()
        .fold((0.0_f32, 0.0_f32), |(sum, count), probability| {
            (sum + probability.ln(), count + 1.0)
        });
    (count > 0.0).then(|| sum / count)
}

/// `text` with its loops collapsed, or empty when `stats` mark it as
/// invented.
pub(crate) fn guard_interim(text: &str, stats: TokenStats) -> String {
    if stats.vetoes() {
        return String::new();
    }
    collapse_loops(text)
}

/// `text` with every run of at least [`LOOP_COPIES`] copies in a row of the
/// same words cut to one copy, ending with the run's last word so its
/// closing punctuation stays.
fn collapse_loops(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>();
    let keys = words
        .iter()
        .map(|word| normalized(word))
        .collect::<Vec<_>>();
    let mut kept = Vec::with_capacity(words.len());
    let mut index = 0;
    while index < words.len() {
        if let Some((width, copies)) = keys.get(index..).and_then(loop_at) {
            let end = index + width * copies;
            kept.extend(words.iter().skip(index).take(width - 1).copied());
            kept.extend(words.get(end - 1).copied());
            index = end;
        } else {
            kept.extend(words.get(index).copied());
            index += 1;
        }
    }
    if kept.len() == words.len() {
        text.to_owned()
    } else {
        kept.join(" ")
    }
}

/// The width and copy count of the narrowest run of words that starts
/// `keys` and repeats at least [`LOOP_COPIES`] times in a row.
fn loop_at(keys: &[String]) -> Option<(usize, usize)> {
    (1..=keys.len() / LOOP_COPIES).find_map(|width| {
        let (gram, rest) = keys.split_at(width);
        let copies = 1 + rest
            .chunks_exact(width)
            .take_while(|chunk| *chunk == gram)
            .count();
        (copies >= LOOP_COPIES).then_some((width, copies))
    })
}

/// `word` lowercased to its letters and digits.
fn normalized(word: &str) -> String {
    word.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

use std::ffi::c_int;
use std::num::NonZeroUsize;
/// b4938 builds its fallback temperature ladder only for a step above zero.
const NO_TEMPERATURE_FALLBACK: f32 = 0.0;
const ENCODER_FRAMES_PER_SECOND: u64 = 50;
const SAMPLES_PER_ENCODER_FRAME: u64 = EnginePolicy::SAMPLE_RATE as u64 / ENCODER_FRAMES_PER_SECOND;
const AUDIO_CTX_MARGIN_FRAMES: u64 = 128;
const AUDIO_CTX_BLOCK_FRAMES: u64 = 64;
const MIN_AUDIO_CTX_FRAMES: u64 = 512;
/// Every whisper model's encoder context; a larger one fails the pass.
const FULL_AUDIO_CTX_FRAMES: u64 = 1500;
const INTERIM_TOKENS_PER_SECOND: u64 = 4;
const MAX_DECODE_THREADS: usize = 4;

/// The settings one role applies to every pass; `None` keeps whisper's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RoleProfile {
    single_segment: bool,
    temperature_inc: Option<f32>,
    /// Whether each pass fits whisper's encoder context to its own audio.
    fit_audio_ctx: bool,
    pub(crate) max_tokens: Option<c_int>,
    pub(crate) n_threads: c_int,
    /// Whether each pass times its tokens, which word ends need. b4938
    /// times no tokens while `no_timestamps` is set, so it is cleared too.
    pub(crate) token_timestamps: bool,
}

impl RoleProfile {
    /// The interim role for a `window_seconds` window on `cores` cores.
    pub(crate) fn interim(window_seconds: u64, cores: usize) -> Self {
        let max_tokens = window_seconds.saturating_mul(INTERIM_TOKENS_PER_SECOND);
        Self {
            single_segment: true,
            temperature_inc: Some(NO_TEMPERATURE_FALLBACK),
            fit_audio_ctx: true,
            max_tokens: Some(c_int::try_from(max_tokens).unwrap_or(c_int::MAX)),
            n_threads: decode_threads(cores),
            token_timestamps: true,
        }
    }

    /// The final role on `cores` cores.
    pub(crate) fn final_pass(cores: usize) -> Self {
        Self {
            single_segment: false,
            temperature_inc: None,
            fit_audio_ctx: false,
            max_tokens: None,
            n_threads: decode_threads(cores),
            token_timestamps: false,
        }
    }

    /// Sets the role's settings on `params` for a pass over `samples`.
    pub(crate) fn apply(&self, params: &mut FullParams, samples: usize) {
        params.set_single_segment(self.single_segment);
        params.set_n_threads(self.n_threads);
        if let Some(value) = self.temperature_inc {
            params.set_temperature_inc(value);
        }
        if self.fit_audio_ctx
            && let Some(value) = interim_audio_ctx(samples)
        {
            params.set_audio_ctx(value);
        }
        if let Some(value) = self.max_tokens {
            params.set_max_tokens(value);
        }
        if self.token_timestamps {
            params.set_token_timestamps(true);
            params.set_no_timestamps(false);
        }
    }
}

/// Encoder frames covering `samples` plus a margin, in whole blocks; `None`
/// when that reaches past the model's full context.
fn interim_audio_ctx(samples: usize) -> Option<c_int> {
    let frames = u64::try_from(samples)
        .unwrap_or(u64::MAX)
        .div_ceil(SAMPLES_PER_ENCODER_FRAME)
        .saturating_add(AUDIO_CTX_MARGIN_FRAMES)
        .div_ceil(AUDIO_CTX_BLOCK_FRAMES)
        .saturating_mul(AUDIO_CTX_BLOCK_FRAMES)
        .max(MIN_AUDIO_CTX_FRAMES);
    if frames > FULL_AUDIO_CTX_FRAMES {
        return None;
    }
    c_int::try_from(frames).ok()
}

/// Processor threads for one role, leaving the other half of `cores` to
/// the other role.
fn decode_threads(cores: usize) -> c_int {
    let threads = (cores / 2).clamp(1, MAX_DECODE_THREADS);
    c_int::try_from(threads).unwrap_or(1)
}

/// The cores this process may use; one when the system cannot say.
pub(crate) fn available_cores() -> usize {
    std::thread::available_parallelism().map_or(1, NonZeroUsize::get)
}

/// The most characters a prompt may hold.
pub(crate) const MAX_PROMPT_CHARS: usize = 800;
/// The most tokens whisper takes as a prompt.
const MAX_PROMPT_TOKENS: usize = 224;
/// A final pass's room for the glossary: half, the text so far taking the
/// rest.
pub(crate) const GLOSSARY_TOKEN_BUDGET: usize = MAX_PROMPT_TOKENS / 2;

/// The last `max` bytes of `text`, starting at a character.
fn tail_chars(text: &str, max: usize) -> &str {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// `text` without null bytes.
fn without_nulls(text: &str) -> String {
    text.chars()
        .filter(|&character| character != '\0')
        .collect()
}

/// `prompt` without null bytes, keeping its last [`MAX_PROMPT_CHARS`].
pub(crate) fn sanitize_prompt(prompt: &str) -> String {
    tail_chars(&without_nulls(prompt), MAX_PROMPT_CHARS).to_owned()
}

/// `Glossary: a, b.` of the cleaned, non-empty terms; `None` without any.
fn glossary_prompt(vocabulary: &[String]) -> Option<String> {
    let terms: Vec<String> = vocabulary
        .iter()
        .map(|term| without_nulls(term.trim()))
        .filter(|term| !term.is_empty())
        .collect();
    if terms.is_empty() {
        return None;
    }
    Some(format!("Glossary: {}.", terms.join(", ")))
}

/// How many tokens `context`'s model makes of `text`.
fn token_count(context: &WhisperContext, text: &str) -> usize {
    context
        .tokenize(text, text.len().max(1))
        .map_or(usize::MAX, |tokens| tokens.len())
}

/// The glossary of the leading terms of `vocabulary` that fit `budget`
/// tokens of `context`'s model. A cut is warned of only while `warned`
/// is false, which it then sets: once per role (S-23.2).
pub(crate) fn fit_glossary(
    context: &WhisperContext,
    vocabulary: &[String],
    budget: usize,
    warned: &mut bool,
) -> Option<String> {
    fit_glossary_counted(
        vocabulary,
        budget,
        |text| token_count(context, text),
        warned,
    )
}

/// [`fit_glossary`], counting tokens with `count`: the trailing terms go
/// first, with a warning (S-23.2).
fn fit_glossary_counted(
    vocabulary: &[String],
    budget: usize,
    count: impl Fn(&str) -> usize,
    warned: &mut bool,
) -> Option<String> {
    let mut len = vocabulary.len();
    let mut fitted = glossary_prompt(vocabulary)?;
    while fitted.len() > MAX_PROMPT_CHARS || count(&fitted) > budget {
        len -= 1;
        if len == 0 {
            if !std::mem::replace(warned, true) {
                tracing::warn!("no vocabulary term fits the speech model's prompt room");
            }
            return None;
        }
        fitted = glossary_prompt(&vocabulary[..len])?;
    }
    if len < vocabulary.len() && !std::mem::replace(warned, true) {
        tracing::warn!(
            kept = len,
            dropped = vocabulary.len() - len,
            "[stt] vocabulary cut to fit the speech model's prompt room"
        );
    }
    Some(fitted)
}

/// A final pass's prompt: `glossary`, then as much of the end of
/// `transcript` (the text so far) as fits, cut at a word.
pub(crate) fn final_prompt(
    context: &WhisperContext,
    glossary: Option<&str>,
    transcript: &str,
) -> String {
    final_prompt_counted(glossary, transcript, |text| token_count(context, text))
}

/// [`final_prompt`], counting tokens with `count`.
fn final_prompt_counted(
    glossary: Option<&str>,
    transcript: &str,
    count: impl Fn(&str) -> usize,
) -> String {
    let Some(glossary) = glossary else {
        return sanitize_prompt(transcript);
    };
    let cleaned = without_nulls(transcript);
    let char_budget = MAX_PROMPT_CHARS.saturating_sub(glossary.len() + 1);
    let mut tail = tail_chars(&cleaned, char_budget).trim_start();
    loop {
        if tail.is_empty() {
            return glossary.to_owned();
        }
        let combined = format!("{glossary} {tail}");
        if count(&combined) <= MAX_PROMPT_TOKENS {
            return combined;
        }
        tail = match tail.find(char::is_whitespace) {
            Some(index) => tail[index..].trim_start(),
            None => "",
        };
    }
}

/// An interim pass's prompt: the glossary alone, within the whole room;
/// `warned` as for [`fit_glossary`].
pub(crate) fn interim_prompt(
    context: &WhisperContext,
    vocabulary: &[String],
    warned: &mut bool,
) -> Option<String> {
    interim_prompt_counted(vocabulary, |text| token_count(context, text), warned)
}

/// [`interim_prompt`], counting tokens with `count`.
fn interim_prompt_counted(
    vocabulary: &[String],
    count: impl Fn(&str) -> usize,
    warned: &mut bool,
) -> Option<String> {
    fit_glossary_counted(vocabulary, MAX_PROMPT_TOKENS, count, warned)
}

use crate::speech::engine::DetectorError;
use crate::speech::engine::SpeechDetector;
use crate::speech::runtime::SileroSource;
use crate::speech::whisper::VadContext;
/// A chunk at or above this probability starts speech.
const SPEECH_START_PROBABILITY: f32 = 0.5;
/// Speech holds until a chunk falls below this probability.
const SPEECH_END_PROBABILITY: f32 = 0.35;

/// Judges 512-sample chunks of 16 kHz audio with the Silero model, whose
/// state carries from each chunk to the next.
#[derive(Debug)]
pub(crate) struct SileroDetector {
    context: VadContext,
    hysteresis: Hysteresis,
}

impl SileroDetector {
    /// Loads the Silero model at `model` through `library`. whisper reads
    /// the file without checking it, so it must already match its pin.
    ///
    /// # Errors
    /// [`DetectorError::Load`] when whisper cannot load it.
    pub(crate) fn new(library: &WhisperLibrary, model: &Path) -> Result<Self, DetectorError> {
        let context = VadContext::new(library, model)
            .map_err(|error| DetectorError::load(error.to_string()))?;
        Ok(Self {
            context,
            hysteresis: Hysteresis::default(),
        })
    }
}

/// The whisper library opens a Silero detector for each take.
impl SileroSource for WhisperLibrary {
    fn load(&self, model: &Path) -> Result<Box<dyn SpeechDetector>, DetectorError> {
        Ok(Box::new(SileroDetector::new(self, model)?))
    }
}

impl SpeechDetector for SileroDetector {
    fn classify(&mut self, chunk: &[f32]) -> Result<bool, DetectorError> {
        let probability = self
            .context
            .detect_chunk(chunk)
            .map_err(|error| DetectorError::inference(error.to_string()))?;
        Ok(self.hysteresis.decide(validated(probability)?))
    }
}

/// Speech starts at [`SPEECH_START_PROBABILITY`] and holds until a chunk
/// falls below [`SPEECH_END_PROBABILITY`]: in between, the last decision
/// stays.
#[derive(Clone, Copy, Debug, Default)]
struct Hysteresis {
    speaking: bool,
}

impl Hysteresis {
    fn decide(&mut self, probability: f32) -> bool {
        let threshold = if self.speaking {
            SPEECH_END_PROBABILITY
        } else {
            SPEECH_START_PROBABILITY
        };
        self.speaking = probability >= threshold;
        self.speaking
    }
}

/// `probability` when it lies in 0 to 1. A failed window still reports
/// success, so any other value is a failure.
fn validated(probability: f32) -> Result<f32, DetectorError> {
    if (0.0..=1.0).contains(&probability) {
        Ok(probability)
    } else {
        Err(DetectorError::inference(format!(
            "Silero probability {probability} is outside 0 to 1"
        )))
    }
}

/// One second of audio.
const WARM_UP_SAMPLES: usize = EnginePolicy::SAMPLE_RATE;
/// The noise's peak. Its loudness, about 0.006, clears the silence gate's
/// 0.001, as every buffer a real pass hands whisper does.
const WARM_UP_PEAK: f32 = 0.01;
const WARM_UP_SCALE: f32 = WARM_UP_PEAK / 32_768.0;
const WARM_UP_SEED: u32 = 0x9E37_79B9;

impl WhisperDecoder {
    /// Runs one pass over the warm-up noise with this decoder's settings
    /// and drops its text.
    pub(crate) fn warm_up(&mut self) -> Result<(), TranscribeError> {
        transcribe_blocking(
            &mut self.state,
            &warm_up_samples(),
            None,
            &self.profile,
            None,
        )?;
        Ok(())
    }
}

/// One second of quiet xorshift noise, the same each time.
pub(crate) fn warm_up_samples() -> Vec<f32> {
    let mut state = WARM_UP_SEED;
    (0..WARM_UP_SAMPLES)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let [high, low, ..] = state.to_be_bytes();
            f32::from(i16::from_be_bytes([high, low])) * WARM_UP_SCALE
        })
        .collect()
}

use std::time::Duration;
const MICROS_PER_SECOND: u128 = 1_000_000;

/// Where each word of `state`'s latest pass ends, in samples from its first
/// sample and held within its `window` samples; empty when the pass timed
/// no tokens.
pub(crate) fn pass_word_ends(
    state: &WhisperState,
    window: usize,
) -> Result<Vec<u64>, WhisperError> {
    let mut tokens = Vec::new();
    for segment in 0..state.segment_count() {
        for token in 0..state.token_count(segment)? {
            let Some(span) = state.token_span(segment, token)? else {
                return Ok(Vec::new());
            };
            tokens.push((state.token_text(segment, token)?, span.end));
        }
    }
    let window = u64::try_from(window).unwrap_or(u64::MAX);
    Ok(word_ends(
        tokens.iter().map(|(text, end)| (text.as_str(), *end)),
        window,
    ))
}

/// The end of each word (split at white space) `tokens` spell, in samples
/// from the first sample and held at `window`. A word ends where the last
/// token adding a character to it ends; special tokens, which whisper
/// names `[_..._]`, spell nothing.
pub(crate) fn word_ends<'a>(
    tokens: impl IntoIterator<Item = (&'a str, Duration)>,
    window: u64,
) -> Vec<u64> {
    let mut ends = Vec::new();
    let mut in_word = false;
    for (text, end) in tokens {
        if text.starts_with("[_") && text.ends_with(']') {
            continue;
        }
        let end = samples(end).min(window);
        for character in text.chars() {
            if character.is_whitespace() {
                in_word = false;
            } else if in_word {
                if let Some(last) = ends.last_mut() {
                    *last = end;
                }
            } else {
                ends.push(end);
                in_word = true;
            }
        }
    }
    ends
}

/// `offset` in 16 kHz samples.
fn samples(offset: Duration) -> u64 {
    let rate = u128::try_from(EnginePolicy::SAMPLE_RATE).unwrap_or(u128::MAX);
    u64::try_from(offset.as_micros().saturating_mul(rate) / MICROS_PER_SECOND).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "backend-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "backend-guard-tests.rs"]
mod guard_tests;

#[cfg(test)]
#[path = "backend-profile-tests.rs"]
mod profile_tests;

#[cfg(test)]
#[path = "backend-prompt-tests.rs"]
mod prompt_tests;

#[cfg(test)]
#[path = "backend-silero-tests.rs"]
mod silero_tests;

#[cfg(test)]
#[path = "backend-words-tests.rs"]
mod words_tests;
