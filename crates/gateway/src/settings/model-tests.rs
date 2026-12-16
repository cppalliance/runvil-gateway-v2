use super::GpuLayers;
use super::Hold;
use super::LocalModel;
use crate::settings::parse;
use std::path::Path;
/// The one `[[local_model]]` entry of a settings file, written `lines`
/// after its name and source.
fn entry(lines: &str) -> LocalModel {
    let text = format!(
        "config-version = 0\n[server]\napi_key = \"k\"\n\
         [[local_model]]\nname = \"m\"\nsource = \"C:/m.gguf\"\n{lines}"
    );
    parse(Path::new("s.toml"), &text)
        .unwrap()
        .local_models
        .remove(0)
}

#[test]
fn s11_1_left_out_keys_take_this_specs_defaults() {
    // Left out: the model server's own slots, automatic placement, flash
    // attention on, and no longest reply; not the existing Gateway's own
    // defaults (99 layers, compressed memory).
    let plain = entry("");
    assert_eq!(plain.parallel, None);
    assert_eq!(plain.gpu_layers, GpuLayers::Auto);
    assert!(plain.flash_attention());
    assert_eq!(plain.n_predict, None);
    assert_eq!((plain.key_format(), plain.value_format()), (None, None));
    // `"auto"` is the same as leaving it out.
    assert_eq!(entry("gpu_layers = \"auto\"\n").gpu_layers, GpuLayers::Auto);
    // Each key as written.
    let told = entry(
        "parallel = 2\ngpu_layers = 99\nflash_attention = false\nn_predict = 512\n\
         cache_type_k = \"q8_0\"\ncache_type_v = \"q4_0\"\n",
    );
    assert_eq!(told.parallel, Some(2));
    assert_eq!(told.gpu_layers, GpuLayers::Layers(99));
    assert!(!told.flash_attention());
    assert_eq!(told.n_predict, Some(512));
    assert_eq!(
        (told.key_format(), told.value_format()),
        (Some("q8_0"), Some("q4_0"))
    );
    assert_eq!(entry("gpu_layers = 0\n").gpu_layers, GpuLayers::Layers(0));
    assert_eq!(entry("gpu_layers = -1\n").gpu_layers, GpuLayers::LlamaCpp);
    assert!(entry("flash_attention = true\n").flash_attention());
    assert_eq!(entry("n_predict = -1\n").n_predict, Some(-1));
    // The default entry is the same as one with every key left out.
    assert_eq!(
        LocalModel {
            name: "m".to_owned(),
            source: "C:/m.gguf".to_owned(),
            ..LocalModel::default()
        },
        plain
    );
}

#[test]
fn s11_3_s11_23_extra_args_and_env_are_read_as_written() {
    let plain = entry("");
    assert!(plain.extra_args.is_empty());
    assert_eq!(plain.env.iter().count(), 0);
    let told = entry(
        "extra_args = [\"--threads\", \"3\", \" -c \"]\n\
         env = { RGW_B = \"two\", RGW_A = \"\", LLAMA_API_KEY = \"own\" }\n",
    );
    assert_eq!(told.extra_args, ["--threads", "3", " -c "]);
    let names: Vec<(&str, &str)> = told
        .env
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        names,
        [("LLAMA_API_KEY", "own"), ("RGW_A", ""), ("RGW_B", "two")]
    );
}

#[test]
fn s11_23_env_values_never_show_in_debug_output() {
    // A value may be a key (D-146): debug output names the variables only.
    let told = entry("env = { RGW_SECRET = \"sk-do-not-print-1234\" }\n");
    let shown = format!("{told:?} {:?}", told.env);
    assert!(shown.contains("RGW_SECRET"), "{shown}");
    assert!(!shown.contains("sk-do-not-print-1234"), "{shown}");
}

#[test]
fn s11_9_s11_10_batch_cache_and_memory_settings_are_read() {
    let plain = entry("");
    assert_eq!(
        (
            plain.n_batch,
            plain.n_ubatch,
            plain.ctx_checkpoints,
            plain.cache_ram
        ),
        (None, None, None, None)
    );
    assert_eq!(plain.memory_mapping(), None);
    let told = entry(
        "n_batch = 4096\nn_ubatch = 512\nctx_checkpoints = 0\ncache_ram = -1\n\
         memory_mapping = \" Mmap-Mlock \"\n",
    );
    assert_eq!(
        (
            told.n_batch,
            told.n_ubatch,
            told.ctx_checkpoints,
            told.cache_ram
        ),
        (Some(4096), Some(512), Some(0), Some(-1))
    );
    // Spaces and letter case aside (S-11.2); `auto` gives nothing.
    assert_eq!(told.memory_mapping(), Some("mmap-mlock"));
    assert_eq!(entry("memory_mapping = \"AUTO\"\n").memory_mapping(), None);
    for value in ["none", "mmap", "mlock", "direct-io"] {
        let mapped = entry(&format!("memory_mapping = \"{value}\"\n"));
        assert_eq!(mapped.memory_mapping(), Some(value));
    }
}

#[test]
fn s2_23_s11_10_pin_in_memory_and_reserve_ram_are_read() {
    let read = |local: &str| {
        let text = format!("config-version = 0\n[server]\napi_key = \"k\"\n[local]\n{local}");
        parse(Path::new("s.toml"), &text).unwrap().hold
    };
    // Left out: not pinned, and memory may be reserved.
    assert_eq!(
        read(""),
        Hold {
            pin_in_memory: false,
            reserve_ram: true
        }
    );
    assert_eq!(read(""), Hold::default());
    assert_eq!(
        read("pin_in_memory = true\nreserve_ram = false\n"),
        Hold {
            pin_in_memory: true,
            reserve_ram: false
        }
    );
}

#[test]
fn s11_18_chat_template_is_read_and_blank_is_not_set() {
    assert_eq!(entry("").chat_template(), None);
    assert_eq!(entry("chat_template = \"  \\n \"\n").chat_template(), None);
    assert_eq!(
        entry("chat_template = '''{{ messages }}'''\n").chat_template(),
        Some("{{ messages }}")
    );
}
