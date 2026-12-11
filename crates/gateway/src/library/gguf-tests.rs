use super::Header;
use super::READ_LIMIT;
use super::TEMPLATE_LIMIT;
use super::parse;
use super::read;
use super::template;
use crate::llama::scratch::Scratch;
use std::time::Duration;
use std::time::Instant;
/// A GGUF header under construction, little-endian, version 3.
pub(crate) struct Builder {
    kv: Vec<u8>,
    kv_count: u64,
    tensors: Vec<u8>,
    tensor_count: u64,
}

impl Builder {
    pub(crate) fn new() -> Self {
        Self {
            kv: Vec::new(),
            kv_count: 0,
            tensors: Vec::new(),
            tensor_count: 0,
        }
    }

    fn key(&mut self, key: &str, kind: u32) {
        self.kv_count += 1;
        self.kv.extend((key.len() as u64).to_le_bytes());
        self.kv.extend(key.as_bytes());
        self.kv.extend(kind.to_le_bytes());
    }

    pub(crate) fn string(mut self, key: &str, value: &str) -> Self {
        self.key(key, 8);
        self.kv.extend((value.len() as u64).to_le_bytes());
        self.kv.extend(value.as_bytes());
        self
    }

    pub(crate) fn u32(mut self, key: &str, value: u32) -> Self {
        self.key(key, 4);
        self.kv.extend(value.to_le_bytes());
        self
    }

    pub(crate) fn u64(mut self, key: &str, value: u64) -> Self {
        self.key(key, 10);
        self.kv.extend(value.to_le_bytes());
        self
    }

    pub(crate) fn i32(mut self, key: &str, value: i32) -> Self {
        self.key(key, 5);
        self.kv.extend(value.to_le_bytes());
        self
    }

    /// An array of `values` strings, like a tokenizer's vocabulary.
    pub(crate) fn strings(mut self, key: &str, values: &[&str]) -> Self {
        self.key(key, 9);
        self.kv.extend(8u32.to_le_bytes());
        self.kv.extend((values.len() as u64).to_le_bytes());
        for value in values {
            self.kv.extend((value.len() as u64).to_le_bytes());
            self.kv.extend(value.as_bytes());
        }
        self
    }

    /// An array of `count` 32-bit numbers.
    pub(crate) fn numbers(mut self, key: &str, count: u64) -> Self {
        self.key(key, 9);
        self.kv.extend(4u32.to_le_bytes());
        self.kv.extend(count.to_le_bytes());
        for n in 0..count {
            self.kv.extend(u32::try_from(n).unwrap().to_le_bytes());
        }
        self
    }

    pub(crate) fn tensor(mut self, name: &str) -> Self {
        self.tensor_count += 1;
        self.tensors.extend((name.len() as u64).to_le_bytes());
        self.tensors.extend(name.as_bytes());
        self.tensors.extend(2u32.to_le_bytes());
        self.tensors.extend(4096u64.to_le_bytes());
        self.tensors.extend(32u64.to_le_bytes());
        self.tensors.extend(0u32.to_le_bytes());
        self.tensors.extend(0u64.to_le_bytes());
        self
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = b"GGUF".to_vec();
        out.extend(3u32.to_le_bytes());
        out.extend(self.tensor_count.to_le_bytes());
        out.extend(self.kv_count.to_le_bytes());
        out.extend(&self.kv);
        out.extend(&self.tensors);
        out
    }
}

/// A small chat model's header: Qwen3 with a 40,960-token context.
pub(crate) fn qwen3() -> Builder {
    Builder::new()
        .string("general.architecture", "qwen3")
        .string("general.name", "Qwen3 4B")
        .u32("general.file_type", 15)
        .strings("tokenizer.ggml.tokens", &["a", "b", "c"])
        .numbers("tokenizer.ggml.token_type", 3)
        .u32("qwen3.context_length", 40_960)
        .string("tokenizer.chat_template", "{{ messages }}")
        .tensor("token_embd.weight")
        .tensor("cl")
        .tensor("blk.0.attn_q.weight")
}

#[test]
fn s9_16_reads_the_architecture_names_file_type_context_and_tensors() {
    let header = parse(&qwen3().bytes()[..]).unwrap();
    assert_eq!(header.architecture.as_deref(), Some("qwen3"));
    assert_eq!(header.names, ["Qwen3 4B"]);
    assert_eq!(header.file_type, Some(15));
    assert_eq!(header.context_length, Some(40_960));
    assert_eq!(header.pooling_type, None);
    assert_eq!(header.cls_tensor, Some(false));
}

#[test]
fn s9_16_keys_of_the_architecture_count_whatever_their_place_and_width() {
    let header = parse(
        &Builder::new()
            .u64("bert.context_length", 512)
            .i32("bert.pooling_type", 1)
            .u32("llama.context_length", 9)
            .string("general.architecture", "bert")
            .string("general.basename", "bge")
            .string("general.base_model.0.name", "org/base")
            .tensor("cls.output.weight")
            .bytes()[..],
    )
    .unwrap();
    assert_eq!(header.context_length, Some(512));
    assert_eq!(header.pooling_type, Some(1));
    assert_eq!(header.names, ["bge", "org/base"]);
    assert_eq!(header.cls_tensor, Some(true));
}

#[test]
fn s9_16_a_negative_number_is_no_value() {
    let header = parse(
        &Builder::new()
            .string("general.architecture", "llama")
            .i32("llama.context_length", -5)
            .bytes()[..],
    )
    .unwrap();
    assert_eq!(header.context_length, None);
}

#[test]
fn s9_16_not_a_gguf_file_reads_as_nothing() {
    assert_eq!(parse(&b"not a model at all"[..]), None);
    assert_eq!(parse(&b""[..]), None);
    let mut old = qwen3().bytes();
    old[4..8].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(parse(&old[..]), None, "version 1 is not read");
    let mut big_endian = qwen3().bytes();
    big_endian[4..8].copy_from_slice(&3u32.to_be_bytes());
    assert_eq!(parse(&big_endian[..]), None);
}

#[test]
fn s9_16_a_file_cut_short_anywhere_never_panics() {
    let whole = qwen3().bytes();
    for end in 0..whole.len() {
        let header = parse(&whole[..end]);
        if let Some(header) = header {
            assert_eq!(
                header.cls_tensor, None,
                "cut at {end}: tensors not all read"
            );
        }
    }
    assert!(parse(&whole[..]).is_some());
}

#[test]
fn s9_16_a_header_cut_in_its_tensors_keeps_its_values() {
    let whole = qwen3().bytes();
    let header = parse(&whole[..whole.len() - 3]).unwrap();
    assert_eq!(header.context_length, Some(40_960));
    assert_eq!(header.cls_tensor, None);
}

#[test]
fn s9_16_random_bytes_never_panic() {
    // A fixed pseudo-random stream, so a failure can be repeated.
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    for round in 0..2_000 {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(if round % 2 == 0 { 3u32 } else { 2u32 }.to_le_bytes());
        for _ in 0..(round % 300) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.push(state.to_le_bytes()[0]);
        }
        let _ = parse(&bytes[..]);
    }
}

#[test]
fn s9_16_hostile_counts_and_lengths_end_quickly_without_huge_allocations() {
    let started = Instant::now();
    let mut huge_counts = b"GGUF".to_vec();
    huge_counts.extend(3u32.to_le_bytes());
    huge_counts.extend(u64::MAX.to_le_bytes());
    huge_counts.extend(u64::MAX.to_le_bytes());
    assert_eq!(parse(&huge_counts[..]), None);

    let mut long_key = b"GGUF".to_vec();
    long_key.extend(3u32.to_le_bytes());
    long_key.extend(0u64.to_le_bytes());
    long_key.extend(1u64.to_le_bytes());
    long_key.extend(u64::MAX.to_le_bytes());
    assert_eq!(parse(&long_key[..]), None);

    let mut long_string = Builder::new().bytes();
    long_string[16..24].copy_from_slice(&1u64.to_le_bytes());
    long_string.extend(20u64.to_le_bytes());
    long_string.extend(b"general.architecture");
    long_string.extend(8u32.to_le_bytes());
    long_string.extend((u64::MAX - 1).to_le_bytes());
    assert_eq!(parse(&long_string[..]), None);

    let mut huge_array = Builder::new().bytes();
    huge_array[16..24].copy_from_slice(&1u64.to_le_bytes());
    huge_array.extend(1u64.to_le_bytes());
    huge_array.extend(b"x");
    huge_array.extend(9u32.to_le_bytes());
    huge_array.extend(12u32.to_le_bytes());
    huge_array.extend((u64::MAX / 4).to_le_bytes());
    assert_eq!(parse(&huge_array[..]), None);

    let mut nested = Builder::new().bytes();
    nested[16..24].copy_from_slice(&1u64.to_le_bytes());
    nested.extend(1u64.to_le_bytes());
    nested.extend(b"x");
    nested.extend(9u32.to_le_bytes());
    for _ in 0..100 {
        nested.extend(9u32.to_le_bytes());
        nested.extend(1u64.to_le_bytes());
    }
    assert_eq!(parse(&nested[..]), None, "arrays nested too deep");

    let mut bad_type = Builder::new().bytes();
    bad_type[16..24].copy_from_slice(&1u64.to_le_bytes());
    bad_type.extend(1u64.to_le_bytes());
    bad_type.extend(b"x");
    bad_type.extend(99u32.to_le_bytes());
    assert_eq!(parse(&bad_type[..]), None);

    let mut many_dims = qwen3().bytes();
    let count_at = 8;
    many_dims[count_at..count_at + 8].copy_from_slice(&4u64.to_le_bytes());
    many_dims.extend(1u64.to_le_bytes());
    many_dims.extend(b"t");
    many_dims.extend(u32::MAX.to_le_bytes());
    let header = parse(&many_dims[..]).unwrap();
    assert_eq!(header.cls_tensor, None);

    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn s9_16_reading_stops_at_the_limit() {
    // A long run of one-byte numbers past the limit: the values before
    // it are kept, the tensors are not read.
    let mut over = qwen3();
    over.tensor_count = 1;
    over.tensors.clear();
    over.tensors.extend(8u64.to_le_bytes());
    over.tensors.extend(b"cls.head");
    let mut bytes = over.bytes();
    // Make the tensor name's length claim more than the limit allows.
    let at = bytes.len() - 16;
    bytes[at..at + 8].copy_from_slice(&(READ_LIMIT + 1).to_le_bytes());
    let header = parse(&bytes[..]).unwrap();
    assert_eq!(header.cls_tensor, None);
}

#[test]
fn s9_16_read_takes_only_a_file_and_reads_nothing_else() {
    let scratch = Scratch::new("gguf-read");
    let file = scratch.join("m.gguf");
    std::fs::write(&file, qwen3().bytes()).unwrap();
    assert_eq!(
        read(&file).and_then(|header| header.context_length),
        Some(40_960)
    );
    assert_eq!(read(scratch.path()), None, "a folder is not read");
    assert_eq!(read(&scratch.join("missing.gguf")), None);
    let empty = scratch.join("empty.gguf");
    std::fs::write(&empty, b"").unwrap();
    assert_eq!(read(&empty), None);
}

#[test]
fn s9_16_a_default_header_knows_nothing() {
    let header = Header::default();
    assert_eq!(header.architecture, None);
    assert!(header.names.is_empty());
}

#[test]
fn s9_16_names_repeated_by_a_hostile_file_are_kept_once_each_and_long_ones_never() {
    let mut builder = Builder::new().string("general.architecture", "llama");
    for _ in 0..1_000 {
        builder = builder
            .string("general.name", "again")
            .string("general.basename", "and again");
    }
    let long = "x".repeat(usize::try_from(super::STRING_LIMIT).unwrap() + 1);
    let header = parse(
        &builder
            .string("general.base_model.0.name", &long)
            .string("general.base_model.0.name", "base")
            .bytes()[..],
    )
    .unwrap();
    assert_eq!(header.names, ["again", "and again", "base"]);
    let long_key = format!("{}.context_length", "a".repeat(1_000));
    let header = parse(
        &Builder::new()
            .string("general.architecture", &"a".repeat(1_000))
            .u32(&long_key, 7)
            .bytes()[..],
    )
    .unwrap();
    assert_eq!(
        header.context_length, None,
        "an architecture key that long is not kept"
    );
}

#[test]
fn s9_19_s9_16_the_built_in_chat_template_is_read_up_to_512_kib() {
    assert_eq!(
        template(&qwen3().bytes()[..]).as_deref(),
        Some("{{ messages }}")
    );
    // None in the header, a file that is not GGUF, a template that is not
    // text or is over 512 KiB (524,288 bytes): none.
    let without = Builder::new().string("general.architecture", "qwen3");
    assert_eq!(template(&without.bytes()[..]), None);
    assert_eq!(template(&b"not a model"[..]), None);
    let number = Builder::new().u32("tokenizer.chat_template", 3);
    assert_eq!(template(&number.bytes()[..]), None);
    assert_eq!(TEMPLATE_LIMIT, 524_288);
    let at_limit = "x".repeat(524_288);
    let big = Builder::new().string("tokenizer.chat_template", &at_limit);
    assert_eq!(
        template(&big.bytes()[..]).map(|text| text.len()),
        Some(524_288)
    );
    let over = format!("{at_limit}y");
    let big = Builder::new().string("tokenizer.chat_template", &over);
    assert_eq!(template(&big.bytes()[..]), None);
    // From a file on disk.
    let scratch = Scratch::new("gguf-template");
    let file = scratch.join("m.gguf");
    std::fs::write(&file, qwen3().bytes()).unwrap();
    assert_eq!(
        super::read_template(&file).as_deref(),
        Some("{{ messages }}")
    );
    assert_eq!(super::read_template(&scratch.join("missing.gguf")), None);
}

#[test]
fn s9_21_reads_the_block_count_the_leading_dense_blocks_and_the_expert_count() {
    // Whatever their place: the architecture comes after them.
    let header = parse(
        &Builder::new()
            .u32("qwen3moe.block_count", 36)
            .u32("qwen3moe.leading_dense_block_count", 2)
            .u32("qwen3moe.expert_count", 128)
            .string("general.architecture", "qwen3moe")
            .bytes()[..],
    )
    .unwrap();
    assert_eq!(header.block_count, Some(36));
    assert_eq!(header.leading_dense_block_count, Some(2));
    assert_eq!(header.expert_count, Some(128));
    // A dense model has neither of the last two.
    let dense = parse(&qwen3().u32("qwen3.block_count", 28).bytes()[..]).unwrap();
    assert_eq!(dense.block_count, Some(28));
    assert_eq!(
        (dense.leading_dense_block_count, dense.expert_count),
        (None, None)
    );
    // Another architecture's keys are not read.
    let other = parse(&qwen3().u32("llama.block_count", 9).bytes()[..]).unwrap();
    assert_eq!(other.block_count, None);
}

#[test]
fn s10_18_s10_21_the_header_gives_the_sizes_the_saved_conversations_need() {
    let header = parse(
        &Builder::new()
            .string("general.architecture", "llama")
            .u32("llama.embedding_length", 64)
            .u32("llama.attention.head_count", 4)
            .u32("llama.attention.head_count_kv", 2)
            .u32("llama.attention.sliding_window", 512)
            .u32("llama.block_count", 2)
            .bytes()[..],
    )
    .unwrap();
    assert_eq!(header.embedding_length, Some(64));
    assert_eq!(header.head_count, Some(4));
    assert_eq!(header.head_count_kv, Some(2));
    assert_eq!(header.sliding_window, Some(512));
    let plain = parse(&qwen3().bytes()[..]).unwrap();
    assert_eq!(plain.sliding_window, None);
    assert_eq!(plain.head_count, None);
}
