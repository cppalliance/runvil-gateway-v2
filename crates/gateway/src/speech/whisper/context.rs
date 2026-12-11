//! A loaded speech model and its decoding states.

use crate::speech::whisper::FullParams;
use crate::speech::whisper::LibraryInner;
use crate::speech::whisper::WhisperError;
use crate::speech::whisper::WhisperLibrary;
use crate::speech::whisper::raw;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_int;
use std::fmt;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
/// The model's pointer, freed on drop; it keeps the library loaded.
struct ContextInner {
    pointer: NonNull<raw::Context>,
    library: Arc<LibraryInner>,
}

impl fmt::Debug for ContextInner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContextInner")
            .field("pointer", &self.pointer)
            .finish_non_exhaustive()
    }
}

impl Drop for ContextInner {
    fn drop(&mut self) {
        // SAFETY: the pointer came from whisper_init_from_file_with_params,
        // is freed only here, and self.library keeps the library loaded.
        unsafe {
            (self.library.functions.free)(self.pointer.as_ptr());
        }
    }
}

/// A loaded speech model. It stays on the thread that loaded it (it is not
/// `Send`): each speech worker loads its own.
#[derive(Debug)]
pub(crate) struct WhisperContext {
    inner: Rc<ContextInner>,
}

/// A text for whisper's narrow C side.
fn c_text(text: &str, value: &'static str) -> Result<CString, WhisperError> {
    CString::new(text).map_err(|source| WhisperError::InteriorNull { value, source })
}

impl WhisperContext {
    /// Loads the model at `model` with whisper's default settings. Blocks
    /// its thread.
    ///
    /// # Errors
    /// [`WhisperError::NonUtf8ModelPath`] or [`WhisperError::InteriorNull`]
    /// when the path cannot cross to C, [`WhisperError::NullContext`] when
    /// whisper refuses the file.
    pub(crate) fn new(library: &WhisperLibrary, model: &Path) -> Result<Self, WhisperError> {
        let Some(model_text) = model.to_str() else {
            return Err(WhisperError::NonUtf8ModelPath {
                path: model.to_path_buf(),
            });
        };
        let model_text = c_text(model_text, "whisper model path")?;
        // SAFETY: the function matches b4938 and takes nothing.
        let defaults = unsafe { (library.inner.functions.context_default_params)() };
        // SAFETY: the function matches b4938, model_text is a live
        // null-terminated path, and the defaults came from the same library.
        let pointer = unsafe {
            (library.inner.functions.init_from_file_with_params)(model_text.as_ptr(), defaults)
        };
        let Some(pointer) = NonNull::new(pointer) else {
            return Err(WhisperError::NullContext {
                path: model.to_path_buf(),
            });
        };
        Ok(Self {
            inner: Rc::new(ContextInner {
                pointer,
                library: Arc::clone(&library.inner),
            }),
        })
    }

    /// A new decoding state for this model.
    ///
    /// # Errors
    /// [`WhisperError::NullState`] when whisper cannot make one.
    pub(crate) fn create_state(&self) -> Result<WhisperState, WhisperError> {
        // SAFETY: the model's pointer is live now and for the state, which
        // keeps an Rc of it.
        let pointer =
            unsafe { (self.inner.library.functions.init_state)(self.inner.pointer.as_ptr()) };
        let Some(pointer) = NonNull::new(pointer) else {
            return Err(WhisperError::NullState);
        };
        Ok(WhisperState {
            pointer,
            context: Rc::clone(&self.inner),
        })
    }

    /// `text` as at most `max` of the model's tokens.
    ///
    /// # Errors
    /// [`WhisperError::InteriorNull`] for a null byte,
    /// [`WhisperError::CountOverflow`] when `max` is beyond C's `int`,
    /// [`WhisperError::TokenBufferTooSmall`] when more tokens are needed,
    /// [`WhisperError::Tokenize`] for another failure.
    pub(crate) fn tokenize(&self, text: &str, max: usize) -> Result<Vec<c_int>, WhisperError> {
        let max_c =
            c_int::try_from(max).map_err(|_| WhisperError::CountOverflow { value: "token" })?;
        let text = c_text(text, "tokenization text")?;
        let mut tokens = vec![0; max];
        // SAFETY: text is null-terminated, tokens has max_c writable
        // entries, and the model's pointer is live for the call.
        let count = unsafe {
            (self.inner.library.functions.tokenize)(
                self.inner.pointer.as_ptr(),
                text.as_ptr(),
                tokens.as_mut_ptr(),
                max_c,
            )
        };
        if count < 0 {
            let required = count
                .checked_abs()
                .and_then(|value| usize::try_from(value).ok())
                .ok_or(WhisperError::Tokenize { code: count })?;
            return Err(WhisperError::TokenBufferTooSmall { required });
        }
        let count = usize::try_from(count).map_err(|_| WhisperError::Tokenize { code: count })?;
        if count > max {
            return Err(WhisperError::TokenBufferTooSmall { required: count });
        }
        tokens.truncate(count);
        Ok(tokens)
    }
}

/// A decoding state of one model, freed on drop; it keeps its model.
#[derive(Debug)]
pub(crate) struct WhisperState {
    pointer: NonNull<raw::State>,
    context: Rc<ContextInner>,
}

impl WhisperState {
    /// One decoding pass over mono 16 kHz audio. Blocks its thread until
    /// the pass ends or its abort flag ([`FullParams::set_abort_flag`])
    /// stops it.
    ///
    /// # Errors
    /// [`WhisperError::CountOverflow`] for more samples than C's `int`
    /// holds, [`WhisperError::Inference`] when whisper fails or is stopped.
    pub(crate) fn full(
        &mut self,
        params: &FullParams,
        samples: &[f32],
    ) -> Result<(), WhisperError> {
        let count = c_int::try_from(samples.len())
            .map_err(|_| WhisperError::CountOverflow { value: "sample" })?;
        let strategy = params.strategy.native_value();
        // SAFETY: the function and its answer use b4938's layout and belong
        // to the state's own library.
        let mut native = unsafe { (self.context.library.functions.full_default_params)(strategy) };
        params.apply(&mut native);
        // SAFETY: the model and state are live and paired; the strings and
        // the abort flag `native` points at are owned by `params`, borrowed
        // for the whole call; samples holds count readable values.
        let code = unsafe {
            (self.context.library.functions.full_with_state)(
                self.context.pointer.as_ptr(),
                self.pointer.as_ptr(),
                native,
                samples.as_ptr(),
                count,
            )
        };
        if code == 0 {
            Ok(())
        } else {
            Err(WhisperError::Inference { code })
        }
    }

    /// How many text segments the last pass gave.
    pub(crate) fn segment_count(&self) -> c_int {
        // SAFETY: the state is live and the call only reads its result.
        unsafe {
            (self.context.library.functions.full_n_segments_from_state)(self.pointer.as_ptr())
        }
    }

    /// One segment's text from the last pass.
    ///
    /// # Errors
    /// [`WhisperError::InvalidSegment`] for a segment the pass did not give,
    /// [`WhisperError::NullSegmentText`] when whisper gives no text.
    pub(crate) fn segment_text(&self, segment: c_int) -> Result<String, WhisperError> {
        self.check_segment(segment)?;
        let functions = &self.context.library.functions;
        // SAFETY: the state is live and the segment is in its last result.
        let text =
            unsafe { (functions.full_get_segment_text_from_state)(self.pointer.as_ptr(), segment) };
        let Some(text) = NonNull::new(text.cast_mut()) else {
            return Err(WhisperError::NullSegmentText { segment });
        };
        // SAFETY: whisper gives a null-terminated string the state owns,
        // copied before the state is used again.
        let text = unsafe { CStr::from_ptr(text.as_ptr()) };
        Ok(text.to_string_lossy().into_owned())
    }

    /// whisper's chance that one segment of the last pass holds no speech.
    ///
    /// # Errors
    /// [`WhisperError::InvalidSegment`] for a segment the pass did not give.
    pub(crate) fn segment_no_speech_probability(
        &self,
        segment: c_int,
    ) -> Result<f32, WhisperError> {
        self.check_segment(segment)?;
        let functions = &self.context.library.functions;
        // SAFETY: the state is live and the segment is in its last result.
        Ok(unsafe {
            (functions.full_get_segment_no_speech_prob_from_state)(self.pointer.as_ptr(), segment)
        })
    }

    /// How many tokens one segment of the last pass has.
    ///
    /// # Errors
    /// [`WhisperError::InvalidSegment`] for a segment the pass did not give.
    pub(crate) fn token_count(&self, segment: c_int) -> Result<c_int, WhisperError> {
        self.check_segment(segment)?;
        let functions = &self.context.library.functions;
        // SAFETY: the state is live and the segment is in its last result.
        Ok(unsafe { (functions.full_n_tokens_from_state)(self.pointer.as_ptr(), segment) })
    }

    /// One token's text from the last pass; whisper names special tokens,
    /// such as a time, `[_..._]`.
    ///
    /// # Errors
    /// [`WhisperError::InvalidSegment`] or [`WhisperError::InvalidToken`]
    /// for one the pass did not give, [`WhisperError::NullTokenText`] when
    /// whisper gives no text.
    pub(crate) fn token_text(&self, segment: c_int, token: c_int) -> Result<String, WhisperError> {
        self.check_token(segment, token)?;
        let functions = &self.context.library.functions;
        // SAFETY: the model and state are live and paired, and both indexes
        // are in the last result (whisper does not check them).
        let text = unsafe {
            (functions.full_get_token_text_from_state)(
                self.context.pointer.as_ptr(),
                self.pointer.as_ptr(),
                segment,
                token,
            )
        };
        let Some(text) = NonNull::new(text.cast_mut()) else {
            return Err(WhisperError::NullTokenText { segment, token });
        };
        // SAFETY: whisper gives a null-terminated string from the model's
        // vocabulary, which self.context keeps alive while it is copied.
        let text = unsafe { CStr::from_ptr(text.as_ptr()) };
        Ok(text.to_string_lossy().into_owned())
    }

    /// whisper's probability for one token of the last pass.
    ///
    /// # Errors
    /// [`WhisperError::InvalidSegment`] or [`WhisperError::InvalidToken`]
    /// for one the pass did not give.
    pub(crate) fn token_probability(
        &self,
        segment: c_int,
        token: c_int,
    ) -> Result<f32, WhisperError> {
        Ok(self.token_data(segment, token)?.p)
    }

    /// Where one token of the last pass sits in its samples; `None` when
    /// the pass did not ask for token times.
    ///
    /// # Errors
    /// [`WhisperError::InvalidSegment`] or [`WhisperError::InvalidToken`]
    /// for one the pass did not give.
    pub(crate) fn token_span(
        &self,
        segment: c_int,
        token: c_int,
    ) -> Result<Option<TokenSpan>, WhisperError> {
        let data = self.token_data(segment, token)?;
        Ok(TokenSpan::from_centiseconds(data.t0, data.t1))
    }

    fn check_segment(&self, segment: c_int) -> Result<(), WhisperError> {
        let count = self.segment_count();
        if segment < 0 || segment >= count {
            return Err(WhisperError::InvalidSegment { segment, count });
        }
        Ok(())
    }

    fn check_token(&self, segment: c_int, token: c_int) -> Result<(), WhisperError> {
        let count = self.token_count(segment)?;
        if token < 0 || token >= count {
            return Err(WhisperError::InvalidToken {
                segment,
                token,
                count,
            });
        }
        Ok(())
    }

    fn token_data(&self, segment: c_int, token: c_int) -> Result<raw::TokenData, WhisperError> {
        self.check_token(segment, token)?;
        let functions = &self.context.library.functions;
        // SAFETY: the state is live and both indexes are in its last result.
        Ok(unsafe {
            (functions.full_get_token_data_from_state)(self.pointer.as_ptr(), segment, token)
        })
    }
}

impl Drop for WhisperState {
    fn drop(&mut self) {
        // SAFETY: the pointer came from whisper_init_state, is freed only
        // here, and self.context keeps its model and library alive.
        unsafe {
            (self.context.library.functions.free_state)(self.pointer.as_ptr());
        }
    }
}

/// Where one decoded token sits in the samples of its pass, from the first
/// sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TokenSpan {
    /// Where the token starts.
    pub(crate) start: Duration,
    /// Where the token ends.
    pub(crate) end: Duration,
}

impl TokenSpan {
    /// From whisper's centiseconds; whisper leaves both at -1 when the pass
    /// asked for no token times.
    pub(crate) fn from_centiseconds(t0: i64, t1: i64) -> Option<Self> {
        let start = u64::try_from(t0).ok()?;
        let end = u64::try_from(t1).ok()?;
        Some(Self {
            start: Duration::from_millis(start.saturating_mul(10)),
            end: Duration::from_millis(end.saturating_mul(10)),
        })
    }
}
