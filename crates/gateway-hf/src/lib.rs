//! Layer 1 Hugging Face Hub client, resumable file and pinned-link downloader,
//! quantization/version picker, rate-limited token validator, and HMAC-tagged
//! streaming relay for `runvil-gateway`.
//!
//! Depends only on `gateway-platform` in the workspace and exposes a single
//! flat facade over private internal modules.

mod error;
mod fetch;
mod hub;
mod label;
mod link;
mod list;
mod own_token;
mod pick;
mod question;
mod record;
mod relay;
mod search;
mod upstream;
mod validate;

#[cfg(test)]
#[path = "scratch-tests.rs"]
pub(crate) mod scratch;

pub use self::error::HfError;
pub use self::fetch::{Wanted, fetch as fetch_file, part_path};
pub use self::hub::{Advice, Hub, client as hub_client, encode_part};
pub use self::label::{file_label, looks_like_quant, preferred as preferred_quant};
pub use self::link::{
    Pinned, check_path as check_pinned_path, ensure as ensure_pinned, file_name as link_file_name,
    is_link, link_folder, own_copy as own_link_copy,
};
pub use self::list::{RepoFile, list as list_repo};
pub use self::own_token::OwnToken;
pub use self::pick::{
    HfSource, is_calibration, is_model_file, is_projector, is_safe_path, parse_source, projector,
    version_files,
};
pub use self::question::{MODEL_API_LIMIT, RepoFacts, ask as ask_repo_facts};
pub use self::record::{
    Copies, Record, RecordFile, has_counted_copy, has_mark as has_download_mark, inside,
    remove as remove_download_mark, write as write_download_record,
    write_mark as write_download_mark,
};
pub use self::relay::{
    Relay, link_host as is_relay_link_host, path_allowed as is_relay_path_allowed,
};
pub use self::search::{
    VersionList, grouped as grouped_versions, hub_query, model_page as validate_model_page,
    repo_part, version_list as validate_version_list, versions as build_versions,
    within_bounds as within_version_bounds,
};
pub use self::upstream::{
    MAX_BODY as MAX_UPSTREAM_BODY, MAX_CARD as MAX_MODEL_CARD, UpstreamAnswer,
    card as fetch_model_card, fetch_json as fetch_upstream_json,
};
pub use self::validate::{Checked, Checks as TokenValidator, Status as CheckStatus};

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support {
    use crate::error::HfError;
    use crate::relay::Relay;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    pub const RELAY_KEY_BYTES: usize = crate::relay::KEY_BYTES;

    #[must_use]
    pub fn link_place_of(models_dir: &Path, link: &str) -> PathBuf {
        crate::link::place_of(models_dir, link)
    }

    #[must_use]
    pub fn pin_path(target: &Path) -> PathBuf {
        crate::link::pin_path(target)
    }

    #[must_use]
    pub fn relay_for_tests(
        key: [u8; RELAY_KEY_BYTES],
        address: &str,
        connect: Duration,
        read: Duration,
        limit: Duration,
    ) -> Relay {
        crate::relay::relay_for_tests(key, address, connect, read, limit)
    }

    #[must_use]
    pub fn relay_tag_of(key: &[u8], address: &str) -> String {
        crate::relay::tag_of(key, address)
    }

    #[must_use]
    pub fn upstream_refused_error(status: u16, text: &[u8]) -> HfError {
        crate::upstream::refused(status, text)
    }
}
