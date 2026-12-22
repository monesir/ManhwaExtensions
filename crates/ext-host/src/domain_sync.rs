use crate::HostError;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const KEIYOUSHI_INDEX_URL: &str =
    "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.json";

const DEFAULT_TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct DomainsCacheFile {
    updated_at: u64,
    domains: BTreeMap<String, String>,
}

/// Lightweight local domain synchronizer backed by Keiyoushi's live `repo/index.json`.
///
/// Maps `eu.kanade.tachiyomi.extension.<lang>.<slug>` -> `<lang>.<slug>` -> latest `homeUrl`,
/// cached locally on disk so normal calls incur zero network overhead.
pub struct DomainSync {
    http: Client,
    cache_path: PathBuf,
    ttl_secs: u64,
    index_url: String,
    cache: DomainsCacheFile,
}

impl DomainSync {
    pub fn new(cache_path: impl Into<PathBuf>) -> Result<Self, HostError> {
        let cache_path = cache_path.into();
        let http = Client::builder().timeout(Duration::from_secs(20)).build()?;
        let cache = Self::load_cache(&cache_path).unwrap_or_default();
        Ok(Self {
            http,
            cache_path,
            ttl_secs: DEFAULT_TTL_SECS,
            index_url: KEIYOUSHI_INDEX_URL.to_string(),
            cache,
        })
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn load_cache(path: &Path) -> Option<DomainsCacheFile> {
        let text = fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn is_stale(&self) -> bool {
        self.cache.domains.is_empty()
            || Self::now_secs().saturating_sub(self.cache.updated_at) >= self.ttl_secs
    }

    /// Force-refresh the domain map from Keiyoushi's live `index.json` and persist it locally.
    pub fn refresh(&mut self) -> Result<usize, HostError> {
        let body = self
            .http
            .get(&self.index_url)
            .send()?
            .error_for_status()?
            .text()?;
        let parsed: KeiyoushiIndex = serde_json::from_str(&body)?;

        let mut domains = BTreeMap::new();
        for ext in parsed.extension_list.extensions {
            let Some(short_id) = ext
                .package_name
                .strip_prefix("eu.kanade.tachiyomi.extension.")
            else {
                continue;
            };
            if let Some(src) = ext
                .sources
                .into_iter()
                .find(|s| !s.home_url.trim().is_empty())
            {
                domains.insert(
                    short_id.to_string(),
                    src.home_url.trim_end_matches('/').to_string(),
                );
            }
        }

        let count = domains.len();
        self.cache = DomainsCacheFile {
            updated_at: Self::now_secs(),
            domains,
        };
        if let Some(parent) = self.cache_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&self.cache_path, serde_json::to_string_pretty(&self.cache)?)?;
        Ok(count)
    }

    /// Look up the latest known `base_url` for an extension ID (e.g. `"ar.teamx"`),
    /// refreshing automatically if the local cache is missing or older than 24h.
    pub fn get_domain(&mut self, ext_id: &str) -> Result<Option<String>, HostError> {
        if self.is_stale() {
            let _ = self.refresh();
        }
        Ok(self.cache.domains.get(ext_id).cloned())
    }

    /// Return the full in-memory domain map (refreshing if stale).
    pub fn domains(&mut self) -> Result<&BTreeMap<String, String>, HostError> {
        if self.is_stale() {
            self.refresh()?;
        }
        Ok(&self.cache.domains)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeiyoushiIndex {
    extension_list: KeiyoushiExtensionList,
}

#[derive(Debug, Deserialize)]
struct KeiyoushiExtensionList {
    #[serde(default)]
    extensions: Vec<KeiyoushiExtension>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeiyoushiExtension {
    package_name: String,
    #[serde(default)]
    sources: Vec<KeiyoushiSource>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeiyoushiSource {
    #[serde(default)]
    home_url: String,
}
