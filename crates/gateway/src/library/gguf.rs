//! Reading a model file's GGUF header (S-9.16): the keys S-9.16's rules
//! use, and whether a tensor is named `cls.*`; and, on its own, the
//! built-in chat template (S-9.19).
//!
//! A model file is outside input, so the reader never trusts it: it reads
//! at most [`READ_LIMIT`] bytes, checks every count and length against what
//! is left before reading or skipping, never allocates more than
//! [`STRING_LIMIT`] bytes for a value it keeps, skips long arrays without
//! reading them element by element where their size is fixed, and refuses
//! arrays nested deeper than [`NESTING_LIMIT`]. A file that is not GGUF
//! (version 2 or 3, little-endian), or whose keys cannot all be read, reads
//! as nothing; a header whose keys were read but whose tensor list was cut
//! short keeps its values, with the tensors not read (S-9.16: only the
//! names then decide some answers).
//!
//! The GGUF layout is the GGUF specification's
//! (<https://github.com/ggml-org/ggml/blob/master/docs/gguf.md>).

use std::fs::File;
use std::io;
use std::io::BufReader;
use std::io::Read;
use std::path::Path;
/// The most bytes of a file that are read: a header with a large
/// tokenizer fits well within it.
pub(crate) const READ_LIMIT: u64 = 64 * 1024 * 1024;

/// The longest key read.
const KEY_LIMIT: u64 = 64 * 1024;

/// The longest `<arch>.<field>` key kept.
const ARCHITECTURE_KEY_LIMIT: usize = 256;

/// The longest text value kept; longer ones are skipped.
const STRING_LIMIT: u64 = 4 * 1024;

/// The longest built-in chat template answered (S-9.19): 512 KiB.
pub(crate) const TEMPLATE_LIMIT: u64 = 512 * 1024;

/// How deep arrays may nest.
const NESTING_LIMIT: u32 = 3;

/// The most dimensions a tensor may have (GGML's own limit is 4).
const DIMENSIONS_LIMIT: u32 = 8;

/// The ends of the keys `<arch>.<field>` that are kept.
const FIELDS: [&str; 9] = [
    ".context_length",
    ".pooling_type",
    ".block_count",
    ".leading_dense_block_count",
    ".expert_count",
    ".embedding_length",
    ".attention.head_count",
    ".attention.head_count_kv",
    ".attention.sliding_window",
];

/// Value types of GGUF.
const STRING: u32 = 8;
const ARRAY: u32 = 9;

/// What S-9.16's rules use of a header.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Header {
    /// `general.architecture`.
    pub(crate) architecture: Option<String>,
    /// The first value of each of `general.name`, `general.basename` and
    /// `general.base_model.0.name`, those present, in the file's order.
    pub(crate) names: Vec<String>,
    /// `general.file_type`.
    pub(crate) file_type: Option<u64>,
    /// `<arch>.context_length`.
    pub(crate) context_length: Option<u64>,
    /// `<arch>.pooling_type`.
    pub(crate) pooling_type: Option<u64>,
    /// `<arch>.block_count`.
    pub(crate) block_count: Option<u64>,
    /// `<arch>.leading_dense_block_count`.
    pub(crate) leading_dense_block_count: Option<u64>,
    /// `<arch>.expert_count`.
    pub(crate) expert_count: Option<u64>,
    /// `<arch>.embedding_length` (S-10.21).
    pub(crate) embedding_length: Option<u64>,
    /// `<arch>.attention.head_count` (S-10.21).
    pub(crate) head_count: Option<u64>,
    /// `<arch>.attention.head_count_kv` (S-10.21).
    pub(crate) head_count_kv: Option<u64>,
    /// `<arch>.attention.sliding_window` (S-10.18).
    pub(crate) sliding_window: Option<u64>,
    /// Whether a tensor is named `cls.*`; `None` when the tensor names were
    /// not all read.
    pub(crate) cls_tensor: Option<bool>,
}

/// The file was cut short, or holds something no GGUF file does.
#[derive(Debug)]
struct Bad;

/// A reader that never reads past its limit.
struct Limited<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Limited<R> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Bad> {
        let mut buffer = [0u8; N];
        let wanted = u64::try_from(N).map_err(|_| Bad)?;
        if wanted > self.left {
            return Err(Bad);
        }
        self.inner.read_exact(&mut buffer).map_err(|_| Bad)?;
        self.left -= wanted;
        Ok(buffer)
    }

    fn u32(&mut self) -> Result<u32, Bad> {
        self.bytes().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, Bad> {
        self.bytes().map(u64::from_le_bytes)
    }

    /// Skips `count` bytes.
    fn skip(&mut self, count: u64) -> Result<(), Bad> {
        if count > self.left {
            return Err(Bad);
        }
        let copied =
            io::copy(&mut (&mut self.inner).take(count), &mut io::sink()).map_err(|_| Bad)?;
        if copied != count {
            return Err(Bad);
        }
        self.left -= count;
        Ok(())
    }

    /// A text of at most `limit` bytes, or `None` (skipped) when it is
    /// longer or not UTF-8.
    fn text(&mut self, limit: u64) -> Result<Option<String>, Bad> {
        let length = self.u64()?;
        if length > self.left {
            return Err(Bad);
        }
        if length > limit {
            self.skip(length)?;
            return Ok(None);
        }
        let size = usize::try_from(length).map_err(|_| Bad)?;
        let mut buffer = vec![0u8; size];
        self.inner.read_exact(&mut buffer).map_err(|_| Bad)?;
        self.left -= length;
        Ok(String::from_utf8(buffer).ok())
    }

    /// A value of type `kind` read as a whole number, or skipped (`None`).
    fn value(&mut self, kind: u32, depth: u32) -> Result<Option<Value>, Bad> {
        let number = match kind {
            0 => u64::from(self.bytes::<1>()?[0]),
            1 => return Ok(signed(i64::from(i8::from_le_bytes(self.bytes()?)))),
            2 => u64::from(u16::from_le_bytes(self.bytes()?)),
            3 => return Ok(signed(i64::from(i16::from_le_bytes(self.bytes()?)))),
            4 => u64::from(self.u32()?),
            5 => return Ok(signed(i64::from(i32::from_le_bytes(self.bytes()?)))),
            10 => self.u64()?,
            11 => return Ok(signed(i64::from_le_bytes(self.bytes()?))),
            STRING => return Ok(self.text(STRING_LIMIT)?.map(Value::Text)),
            ARRAY => {
                self.skip_array(depth)?;
                return Ok(None);
            }
            other => {
                self.skip(fixed_size(other).ok_or(Bad)?)?;
                return Ok(None);
            }
        };
        Ok(Some(Value::Number(number)))
    }

    /// Skips an array's type, count and elements.
    fn skip_array(&mut self, depth: u32) -> Result<(), Bad> {
        if depth >= NESTING_LIMIT {
            return Err(Bad);
        }
        let kind = self.u32()?;
        let count = self.u64()?;
        if let Some(size) = fixed_size(kind) {
            return self.skip(count.checked_mul(size).ok_or(Bad)?);
        }
        for _ in 0..count {
            match kind {
                STRING => {
                    let length = self.u64()?;
                    self.skip(length)?;
                }
                ARRAY => self.skip_array(depth + 1)?,
                _ => return Err(Bad),
            }
        }
        Ok(())
    }
}

/// A value kept from the header.
enum Value {
    Number(u64),
    Text(String),
}

/// A signed number as a value: negative numbers are none.
fn signed(number: i64) -> Option<Value> {
    u64::try_from(number).ok().map(Value::Number)
}

/// The size of a value of a fixed-size type, or `None` for text, arrays
/// and unknown types.
fn fixed_size(kind: u32) -> Option<u64> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

/// The file at `path`, read through a buffer, when it is a file.
fn open(path: &Path) -> Option<BufReader<File>> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Some(BufReader::new(file))
}

/// The header of the file at `path`, or `None` when it is not a file or
/// not GGUF.
pub(crate) fn read(path: &Path) -> Option<Header> {
    parse(open(path)?)
}

/// `source` read as GGUF up to its keys: the reader, the number of
/// tensors and the number of keys; `None` when it is not GGUF.
fn start<R: Read>(source: R) -> Option<(Limited<R>, u64, u64)> {
    let mut reader = Limited {
        inner: source,
        left: READ_LIMIT,
    };
    if &reader.bytes::<4>().ok()? != b"GGUF" {
        return None;
    }
    let version = reader.u32().ok()?;
    if !matches!(version, 2 | 3) {
        return None;
    }
    let tensor_count = reader.u64().ok()?;
    let key_count = reader.u64().ok()?;
    Some((reader, tensor_count, key_count))
}

/// The built-in chat template, `tokenizer.chat_template` (S-9.19), of the
/// file at `path`; `None` as [`template`] says.
pub(crate) fn read_template(path: &Path) -> Option<String> {
    template(open(path)?)
}

/// The built-in chat template read from `source` (S-9.19); `None` when
/// it is not GGUF, has none, or the template is not text or is over
/// [`TEMPLATE_LIMIT`]. The other keys are skipped as [`parse`] skips them.
pub(crate) fn template(source: impl Read) -> Option<String> {
    let (mut reader, _, key_count) = start(source)?;
    for _ in 0..key_count {
        let key = reader.text(KEY_LIMIT).ok()?.unwrap_or_default();
        let kind = reader.u32().ok()?;
        if key == "tokenizer.chat_template" && kind == STRING {
            return reader.text(TEMPLATE_LIMIT).ok()?;
        }
        reader.value(kind, 0).ok()?;
    }
    None
}

/// The header read from `source`, or `None` when it is not GGUF.
pub(crate) fn parse(source: impl Read) -> Option<Header> {
    let (mut reader, tensor_count, key_count) = start(source)?;
    let mut header = Header::default();
    // Numbers of keys `<arch>.<field>`, resolved once the architecture is
    // known (it may come after them).
    let mut by_architecture: Vec<(String, u64)> = Vec::new();
    // The name keys already kept: each is kept once, its first value.
    let mut named: Vec<String> = Vec::new();
    for _ in 0..key_count {
        let key = reader.text(KEY_LIMIT).ok()?.unwrap_or_default();
        let kind = reader.u32().ok()?;
        let value = reader.value(kind, 0).ok()?;
        match (key.as_str(), value) {
            ("general.architecture", Some(Value::Text(text))) => header.architecture = Some(text),
            (
                name @ ("general.name" | "general.basename" | "general.base_model.0.name"),
                Some(Value::Text(text)),
            ) if !named.contains(&name.to_owned()) => {
                named.push(name.to_owned());
                header.names.push(text);
            }
            ("general.file_type", Some(Value::Number(number))) => header.file_type = Some(number),
            (key, Some(Value::Number(number)))
                if FIELDS.iter().any(|field| key.ends_with(field))
                    && by_architecture.len() < 64
                    && key.len() <= ARCHITECTURE_KEY_LIMIT =>
            {
                by_architecture.push((key.to_owned(), number));
            }
            _ => {}
        }
    }
    if let Some(architecture) = &header.architecture {
        let value = |field: &str| {
            let wanted = format!("{architecture}.{field}");
            by_architecture
                .iter()
                .find(|(key, _)| *key == wanted)
                .map(|(_, number)| *number)
        };
        header.context_length = value("context_length");
        header.pooling_type = value("pooling_type");
        header.block_count = value("block_count");
        header.leading_dense_block_count = value("leading_dense_block_count");
        header.expert_count = value("expert_count");
        header.embedding_length = value("embedding_length");
        header.head_count = value("attention.head_count");
        header.head_count_kv = value("attention.head_count_kv");
        header.sliding_window = value("attention.sliding_window");
    }
    header.cls_tensor = cls_tensor(&mut reader, tensor_count).ok();
    Some(header)
}

/// Whether one of the `count` tensors is named `cls.*`.
fn cls_tensor(reader: &mut Limited<impl Read>, count: u64) -> Result<bool, Bad> {
    let mut found = false;
    for _ in 0..count {
        let length = reader.u64()?;
        if length > reader.left {
            return Err(Bad);
        }
        if length >= 4 {
            found |= &reader.bytes::<4>()? == b"cls.";
            reader.skip(length - 4)?;
        } else {
            reader.skip(length)?;
        }
        let dimensions = reader.u32()?;
        if dimensions > DIMENSIONS_LIMIT {
            return Err(Bad);
        }
        reader.skip(u64::from(dimensions) * 8 + 4 + 8)?;
    }
    Ok(found)
}

/// The most delimiter-shaped tokens kept.
pub(crate) const KEPT_LIMIT: usize = 20_000;

/// The longest token read (60 characters of up to 4 bytes, and two
/// delimiters); longer ones cannot be delimiter-shaped.
const TOKEN_LIMIT: u64 = 242;

/// The special tokens S-5.23's step 3 looks for: the template's variable
/// and the header keys that may hold its id, in the order tried.
const SPECIALS: [(&str, &[&str]); 7] = [
    ("bos_token", &["tokenizer.ggml.bos_token_id"]),
    ("eos_token", &["tokenizer.ggml.eos_token_id"]),
    (
        "pad_token",
        &[
            "tokenizer.ggml.padding_token_id",
            "tokenizer.ggml.pad_token_id",
        ],
    ),
    (
        "unk_token",
        &[
            "tokenizer.ggml.unknown_token_id",
            "tokenizer.ggml.unk_token_id",
        ],
    ),
    (
        "sep_token",
        &[
            "tokenizer.ggml.seperator_token_id",
            "tokenizer.ggml.separator_token_id",
        ],
    ),
    ("cls_token", &["tokenizer.ggml.cls_token_id"]),
    ("mask_token", &["tokenizer.ggml.mask_token_id"]),
];

/// What S-5.23 reads of a model file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Source {
    /// The vocabulary's delimiter-shaped tokens, in order, at most
    /// [`KEPT_LIMIT`].
    pub(crate) tokens: Vec<String>,
    /// The special tokens (`bos_token` and so on) whose id the header gives
    /// and that are delimiter-shaped.
    pub(crate) specials: Vec<(&'static str, String)>,
    /// `tokenizer.chat_template`, when text and within
    /// [`TEMPLATE_LIMIT`].
    pub(crate) template: Option<String>,
}

/// Whether the whole of `token` is `<` + 1 to 60 characters with no spaces
/// or angle brackets + `>`, or `[` + 1 to 40 characters with no spaces or
/// square brackets + `]` (S-5.23).
pub(crate) fn delimiter_shaped(token: &str) -> bool {
    let shaped = |open: char, close: char, most: usize| {
        let Some(inner) = token
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
        else {
            return false;
        };
        let length = inner.chars().count();
        (1..=most).contains(&length) && !inner.chars().any(|c| c == ' ' || c == open || c == close)
    };
    shaped('<', '>', 60) || shaped('[', ']', 40)
}

/// The control-word sources of the file at `path`; `None` when it is not a
/// file or not GGUF.
pub(crate) fn read_source(path: &Path) -> Option<Source> {
    source(open(path)?)
}

/// The control-word sources read from `source`; `None` when it is not
/// GGUF or its keys cannot all be read.
pub(crate) fn source(source: impl Read) -> Option<Source> {
    let (mut reader, _, key_count) = start(source)?;
    let mut found = Source::default();
    // The kept tokens with their places, and the ids the header names.
    let mut kept: Vec<(u64, String)> = Vec::new();
    let mut ids: Vec<(String, u64)> = Vec::new();
    for _ in 0..key_count {
        let key = reader.text(KEY_LIMIT).ok()?.unwrap_or_default();
        let kind = reader.u32().ok()?;
        if key == "tokenizer.ggml.tokens" && kind == self::ARRAY {
            kept = tokens(&mut reader).ok()?;
        } else if key == "tokenizer.chat_template" && kind == STRING {
            found.template = reader.text(TEMPLATE_LIMIT).ok()?;
        } else if let Some(self::Value::Number(number)) = reader.value(kind, 0).ok()?
            && key.starts_with("tokenizer.ggml.")
            && ids.len() < 64
        {
            ids.push((key, number));
        }
    }
    for (name, keys) in SPECIALS {
        let id = keys
            .iter()
            .find_map(|wanted| ids.iter().find(|(key, _)| key == wanted))
            .map(|(_, id)| *id);
        if let Some(id) = id
            && let Some((_, token)) = kept.iter().find(|(at, _)| *at == id)
        {
            found.specials.push((name, token.clone()));
        }
    }
    found.tokens = kept.into_iter().map(|(_, token)| token).collect();
    Some(found)
}

/// The delimiter-shaped tokens, with their places, of the string array
/// that follows (type, count, elements).
fn tokens(reader: &mut Limited<impl Read>) -> Result<Vec<(u64, String)>, Bad> {
    let kind = reader.u32()?;
    let count = reader.u64()?;
    if kind != STRING {
        // Not a vocabulary: skipped as any array is.
        if let Some(size) = self::fixed_size(kind) {
            reader.skip(count.checked_mul(size).ok_or(Bad)?)?;
            return Ok(Vec::new());
        }
        return Err(Bad);
    }
    let mut kept = Vec::new();
    for place in 0..count {
        if let Some(token) = reader.text(TOKEN_LIMIT)?
            && delimiter_shaped(&token)
            && kept.len() < KEPT_LIMIT
        {
            kept.push((place, token));
        }
    }
    Ok(kept)
}

#[cfg(test)]
#[path = "gguf-tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "gguf-vocabulary-tests.rs"]
mod vocabulary_tests;
