pub mod abi;
pub mod html;
pub mod http;
pub mod models;

pub use http::HttpClient;
pub use models::{
    Chapter, ExtError, FilterOption, FilterSpec, HttpRequest, HttpResponse, InvokeResult, Page,
    PagedWorks, RepoExtensionEntry, RepoIndex, SearchQuery, SourceManifest, SourceRequest,
    SourceResponse, Work, WorkStatus,
};
pub use scraper;
pub use serde_json;

/// Core contract every manhwa/manga extension implements — mirrors Keiyoushi's `HttpSource`.
pub trait Source {
    fn manifest(&self) -> SourceManifest;

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError>;

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let _ = (client, page);
        Err(ExtError::unsupported("latest updates not supported"))
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError>;

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError>;

    fn chapter_list(&self, client: &dyn HttpClient, work_url: &str)
        -> Result<Vec<Chapter>, ExtError>;

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError>;

    /// Optional declarative filter schema for `search()` (genres, sort, status, etc.).
    fn filter_list(&self) -> Vec<FilterSpec> {
        Vec::new()
    }
}
