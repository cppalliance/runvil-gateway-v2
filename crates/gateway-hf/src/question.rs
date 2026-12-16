//! Probing Hugging Face repository capabilities (`gguf`, `vision`, `embedding`).

use crate::hub::{Body, Hub, Retry, encode_part, read_at_most};
use crate::list;
use serde_json::Value;
use std::time::Duration;

/// Overall timeout for repository capability probes.
pub const MODEL_API_LIMIT: Duration = Duration::from_secs(15);

/// Maximum bytes read from a Hugging Face model metadata JSON page.
pub(crate) const MAX_PAGE: usize = 8 * 1024 * 1024;

const EMBEDDING_TAGS: [&str; 2] = ["sentence-transformers", "feature-extraction"];
const EMBEDDING_PIPELINES: [&str; 2] = ["sentence-similarity", "feature-extraction"];

/// Capability flags inferred from a Hugging Face repository's file tree and
/// model metadata (`false` on timeout or error).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepoFacts {
    /// Repository contains at least one `.gguf` file.
    pub gguf: bool,
    /// Repository contains at least one `.gguf` file with `mmproj` in its path.
    pub vision: bool,
    /// Model metadata indicates an embedding model (`sentence-transformers`,
    /// `feature-extraction`, or `sentence-similarity`).
    pub embedding: bool,
}

/// Queries Hugging Face for `org/repo`'s capability flags, giving both the file
/// listing and metadata lookup `limit` each.
pub async fn ask(hub: Hub, org: &str, repo: &str, limit: Duration) -> RepoFacts {
    let hub = hub.retrying(Retry::Load);
    let files = async {
        match tokio::time::timeout(limit, list::list(&hub, org, repo)).await {
            Ok(Ok(files)) => files.into_iter().map(|file| file.path).collect(),
            Ok(Err(error)) => {
                tracing::debug!("asking about {org}/{repo}: {error}");
                Vec::new()
            }
            Err(_) => {
                tracing::debug!(
                    "asking about {org}/{repo}: the file list took more than {} seconds",
                    limit.as_secs()
                );
                Vec::new()
            }
        }
    };
    let embedding = async {
        tokio::time::timeout(limit, embedding(&hub, org, repo))
            .await
            .unwrap_or(false)
    };
    let (paths, embedding): (Vec<String>, bool) = tokio::join!(files, embedding);
    let ggufs: Vec<String> = paths
        .iter()
        .map(|path| path.to_ascii_lowercase())
        .filter(|path| {
            std::path::Path::new(path)
                .extension()
                .is_some_and(|extension| extension == "gguf")
        })
        .collect();
    RepoFacts {
        gguf: !ggufs.is_empty(),
        vision: ggufs.iter().any(|path| path.contains("mmproj")),
        embedding,
    }
}

async fn embedding(hub: &Hub, org: &str, repo: &str) -> bool {
    let url = format!(
        "{}/api/models/{}/{}",
        hub.base(),
        encode_part(org),
        encode_part(repo)
    );
    let Ok(response) = hub.get(&url, None).await else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(Body::Whole(body)) = read_at_most(response, MAX_PAGE).await else {
        return false;
    };
    let Ok(page) = serde_json::from_slice::<Value>(&body) else {
        return false;
    };
    let tagged = page["tags"].as_array().is_some_and(|tags| {
        tags.iter()
            .filter_map(Value::as_str)
            .any(|tag| EMBEDDING_TAGS.contains(&tag))
    });
    let pipeline = page["pipeline_tag"]
        .as_str()
        .is_some_and(|tag| EMBEDDING_PIPELINES.contains(&tag));
    tagged || pipeline
}

#[cfg(test)]
#[path = "question-tests.rs"]
mod tests;
