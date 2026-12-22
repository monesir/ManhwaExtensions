use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Static metadata describing an extension, mirroring Keiyoushi's source metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceManifest {
    /// Unique stable identifier, e.g. "ar.example_madara"
    pub id: String,
    /// Human-readable source name, e.g. "Example Manhwa"
    pub name: String,
    /// ISO 639-1 language code ("ar", "en", "ko", "all", ...)
    pub lang: String,
    /// Primary base URL of the site
    pub base_url: String,
    /// Monotonically increasing integer version for update checks (like Tachiyomi versionCode)
    pub version_code: u32,
    /// Semantic version string
    pub version: String,
    /// Whether this source serves adult/NSFW content
    pub nsfw: bool,
    /// Optional template name if built on multisrc (e.g. "madara", "mangathemesia")
    pub template: Option<String>,
    /// Supported capabilities
    pub supports_latest: bool,
    pub supports_search: bool,
    /// Optional site icon URL (auto-populated from favicon in `index.min.json` if omitted)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WorkStatus {
    #[default]
    Unknown,
    Ongoing,
    Completed,
    Hiatus,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Work {
    /// Site-relative or absolute canonical URL/key for this work
    pub url: String,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub status: WorkStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PagedWorks {
    pub items: Vec<Work>,
    pub has_next_page: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Chapter {
    /// Site-relative or absolute URL/key for this chapter
    pub url: String,
    pub name: String,
    pub chapter_number: Option<f32>,
    pub scanlator: Option<String>,
    /// Raw date string or Unix timestamp (ms) if parsed
    pub date_text: Option<String>,
    pub date_upload_ms: Option<i64>,
    /// True if the chapter is behind a paywall/coin-lock or login gate
    #[serde(default)]
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub index: u32,
    pub image_url: String,
    /// Optional per-image headers (e.g. Referer)
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchQuery {
    pub query: String,
    pub page: u32,
    #[serde(default)]
    pub filters: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: "GET".to_string(),
            url: url.into(),
            headers: BTreeMap::new(),
            body: None,
        }
    }

    pub fn post_form(url: impl Into<String>, form_body: impl Into<String>) -> Self {
        let mut headers = BTreeMap::new();
        headers.insert(
            "Content-Type".to_string(),
            "application/x-www-form-urlencoded".to_string(),
        );
        Self {
            method: "POST".to_string(),
            url: url.into(),
            headers,
            body: Some(form_body.into()),
        }
    }

    pub fn post_json(url: impl Into<String>, json_body: impl Into<String>) -> Self {
        let mut headers = BTreeMap::new();
        headers.insert("Content-Type".to_string(), "application/json".to_string());
        Self {
            method: "POST".to_string(),
            url: url.into(),
            headers,
            body: Some(json_body.into()),
        }
    }

    pub fn header(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.insert(key.into(), value.into());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtError {
    pub code: String,
    pub message: String,
}

impl ExtError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new("network_error", message)
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self::new("parse_error", message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("unsupported", message)
    }
}

impl std::fmt::Display for ExtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for ExtError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilterOption {
    pub value: String,
    pub label: String,
}

/// Declarative filter schema exposed by `Source::filter_list()`, mirroring Keiyoushi's `FilterList`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FilterSpec {
    Select {
        id: String,
        name: String,
        options: Vec<FilterOption>,
        #[serde(default)]
        default: String,
    },
    Sort {
        id: String,
        name: String,
        options: Vec<FilterOption>,
        #[serde(default)]
        default: String,
    },
    Text {
        id: String,
        name: String,
        #[serde(default)]
        default: String,
    },
    CheckBox {
        id: String,
        name: String,
        #[serde(default)]
        default: bool,
    },
}

/// Wire protocol sent from Host (MCP) -> Guest (.wasm)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SourceRequest {
    Popular { page: u32 },
    Latest { page: u32 },
    Search { query: SearchQuery },
    WorkDetails { work_url: String },
    ChapterList { work_url: String },
    PageList { chapter_url: String },
    FilterList,
}

/// Wire protocol returned from Guest (.wasm) -> Host (MCP)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum SourceResponse {
    Works(PagedWorks),
    Work(Work),
    Chapters(Vec<Chapter>),
    Pages(Vec<Page>),
    Filters(Vec<FilterSpec>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InvokeResult {
    Ok { data: SourceResponse },
    Err { error: ExtError },
}

/// Keiyoushi-style repository index entry (published in `repo/index.min.json`)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoExtensionEntry {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
    pub template: Option<String>,
    /// Relative path inside the repo branch, e.g. "wasm/ar.example_madara.wasm"
    pub wasm_path: String,
    /// SHA-256 hex digest for integrity verification
    pub sha256: String,
    /// Optional default settings injected into a shared template `.wasm` (e.g. `base_url`, `id`, `name`, `lang`)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub default_settings: BTreeMap<String, String>,
    /// True if the upstream site enforces Cloudflare/bot checks and requires browser cookies (`cookie` + `user_agent`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_cookie: bool,
    /// Optional icon URL for UI/client display
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoIndex {
    pub schema_version: u32,
    pub generated_at: String,
    pub extensions: Vec<RepoExtensionEntry>,
}
