//! Per-test temporary scratch directory and loopback HTTP stand-in helpers for
//! `gateway-llama` unit tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug)]
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(test: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "rgw-unit-llama-{test}-{}-{count}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.0.join(relative)
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            removed.unwrap();
            assert!(!self.0.exists());
        }
    }
}

pub(crate) async fn serving(answer: Vec<u8>) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let _ = socket.write_all(&answer).await;
            let _ = socket.shutdown().await;
        }
    });
    address
}

const MEMORY_FORMATS: [&str; 9] = [
    "f16", "bf16", "q8_0", "q4_0", "q4_1", "q5_0", "q5_1", "iq4_nl", "f32",
];

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(from = "AnyValue")]
pub(crate) enum Written {
    Text(String),
    NotText,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum AnyValue {
    Text(String),
    Other(serde::de::IgnoredAny),
}

impl From<AnyValue> for Written {
    fn from(value: AnyValue) -> Self {
        match value {
            AnyValue::Text(text) => Self::Text(text),
            AnyValue::Other(_) => Self::NotText,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(from = "AnyTable")]
pub(crate) struct ModelEnv(pub(crate) Vec<(String, String)>);

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum AnyTable {
    Table(std::collections::BTreeMap<String, AnyValue>),
    Other(serde::de::IgnoredAny),
}

impl From<AnyTable> for ModelEnv {
    fn from(value: AnyTable) -> Self {
        let AnyTable::Table(table) = value else {
            return Self::default();
        };
        Self(
            table
                .into_iter()
                .filter_map(|(name, value)| match value {
                    AnyValue::Text(text) => Some((name, text)),
                    AnyValue::Other(_) => None,
                })
                .collect(),
        )
    }
}

fn text_list<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum AnyList {
        List(Vec<AnyValue>),
        Other(serde::de::IgnoredAny),
    }
    Ok(match AnyList::deserialize(deserializer)? {
        AnyList::List(items) => items
            .into_iter()
            .filter_map(|item| match item {
                AnyValue::Text(text) => Some(text),
                AnyValue::Other(_) => None,
            })
            .collect(),
        AnyList::Other(_) => Vec::new(),
    })
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub(crate) struct TestModel {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) context: Option<u32>,
    #[serde(default)]
    pub(crate) cache_type_k: Option<Written>,
    #[serde(default)]
    pub(crate) cache_type_v: Option<Written>,
    #[serde(default)]
    pub(crate) parallel: Option<u32>,
    #[serde(default)]
    pub(crate) gpu_layers: crate::options::GpuLayers,
    #[serde(default)]
    pub(crate) flash_attention: Option<bool>,
    #[serde(default)]
    pub(crate) n_predict: Option<i64>,
    #[serde(default)]
    pub(crate) n_batch: Option<u32>,
    #[serde(default)]
    pub(crate) n_ubatch: Option<u32>,
    #[serde(default)]
    pub(crate) ctx_checkpoints: Option<u32>,
    #[serde(default)]
    pub(crate) cache_ram: Option<i64>,
    #[serde(default)]
    pub(crate) memory_mapping: Option<Written>,
    #[serde(default)]
    pub(crate) chat_template_file: Option<Written>,
    #[serde(default)]
    pub(crate) chat_template: Option<Written>,
    #[serde(default, deserialize_with = "text_list")]
    pub(crate) extra_args: Vec<String>,
    #[serde(default)]
    pub(crate) env: ModelEnv,
}

fn memory_format(written: Option<&Written>) -> Option<&'static str> {
    let Some(Written::Text(text)) = written else {
        return None;
    };
    let text = text.trim().to_ascii_lowercase();
    MEMORY_FORMATS
        .into_iter()
        .find(|format| *format == text.as_str())
}

impl TestModel {
    pub(crate) fn spec(&self) -> crate::options::ModelArgsSpec<'_> {
        const MAPPINGS: [&str; 5] = ["none", "mmap", "mlock", "mmap-mlock", "direct-io"];
        let memory_mapping = match &self.memory_mapping {
            Some(Written::Text(text)) => {
                let text = text.trim().to_ascii_lowercase();
                MAPPINGS.into_iter().find(|m| *m == text.as_str())
            }
            _ => None,
        };
        let chat_template = match &self.chat_template {
            Some(Written::Text(text)) if !text.trim().is_empty() => Some(text.as_str()),
            _ => None,
        };
        let template_file = match &self.chat_template_file {
            Some(Written::Text(text)) if text.trim().is_empty() => {
                crate::options::TemplateSource::NotSet
            }
            Some(Written::Text(text)) if text.trim_start().starts_with("builtin:") => {
                crate::options::TemplateSource::Builtin
            }
            Some(Written::Text(text)) => crate::options::TemplateSource::Path(text),
            _ => crate::options::TemplateSource::NotSet,
        };
        crate::options::ModelArgsSpec {
            name: &self.name,
            context: self.context,
            parallel: self.parallel,
            gpu_layers: self.gpu_layers,
            flash_attention: self.flash_attention != Some(false),
            key_format: memory_format(self.cache_type_k.as_ref()),
            value_format: memory_format(self.cache_type_v.as_ref()),
            n_batch: self.n_batch,
            n_ubatch: self.n_ubatch,
            ctx_checkpoints: self.ctx_checkpoints,
            cache_ram: self.cache_ram,
            n_predict: self.n_predict,
            memory_mapping,
            chat_template,
            template_file,
            extra_args: &self.extra_args,
            env: &self.env.0,
        }
    }
}
