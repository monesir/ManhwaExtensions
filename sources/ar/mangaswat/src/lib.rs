use manhwa_ext_sdk::html::parse_chapter_number;
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use url::Url;

pub struct MangaSwat;

impl MangaSwat {
    const APP_HOST: &'static str = "appswat.com";
    const API_URL: &'static str = "https://appswat.com/v2/api/v2";
    const DEFAULT_BASE_URL: &'static str = "https://meshmanga.com";

    pub fn new() -> Self {
        Self
    }

    fn to_app_host(raw: &str) -> String {
        if let Ok(mut parsed) = Url::parse(raw) {
            let _ = parsed.set_host(Some(Self::APP_HOST));
            return parsed.to_string();
        }
        raw.to_string()
    }

    fn fetch_list(&self, client: &dyn HttpClient, url: &str) -> Result<PagedWorks, ExtError> {
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("Referer", format!("https://{}/", Self::APP_HOST)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaSwat API returned HTTP {}",
                resp.status
            )));
        }
        let dto: MangaListDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaSwat list JSON error: {e}")))?;

        let items = dto
            .results
            .into_iter()
            .filter_map(|m| {
                let id = m.id.or(m.serie_id)?;
                Some(Work {
                    url: id.to_string(),
                    title: m.title,
                    thumbnail_url: m.poster.map(|p| Self::to_app_host(&p.medium)),
                    ..Default::default()
                })
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: dto.next.is_some(),
        })
    }

    fn extract_id(raw: &str) -> String {
        let trimmed = raw.trim().trim_matches('/');
        if trimmed.chars().all(|c| c.is_ascii_digit()) {
            return trimmed.to_string();
        }
        for seg in trimmed.split('/') {
            if !seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit()) {
                return seg.to_string();
            }
        }
        trimmed.to_string()
    }
}

impl Source for MangaSwat {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangaswat".to_string(),
            name: "MangaSwat".to_string(),
            lang: "ar".to_string(),
            base_url: Self::DEFAULT_BASE_URL.to_string(),
            version_code: 65,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let url = format!(
            "{}/series/?order_by=-followers_count&page_size=50&page={page}",
            Self::API_URL
        );
        self.fetch_list(client, &url)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let url = format!(
            "{}/series/releases/?page_size=50&page={page}",
            Self::API_URL
        );
        self.fetch_list(client, &url)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let page = query.page.max(1);
        let encoded: String =
            url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
        let url = format!(
            "{}/series/?search={encoded}&page_size=50&page={page}",
            Self::API_URL
        );
        self.fetch_list(client, &url)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let id = Self::extract_id(work_url);
        let url = format!("{}/series/{id}/", Self::API_URL);
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaSwat details returned HTTP {}",
                resp.status
            )));
        }
        let dto: MangaDetailsDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaSwat details JSON error: {e}")))?;

        let status = match dto.status.as_ref().map(|s| s.id) {
            Some(79) => WorkStatus::Ongoing,
            Some(80) => WorkStatus::Completed,
            Some(81) => WorkStatus::Hiatus,
            _ => WorkStatus::Unknown,
        };
        let mut genres: Vec<String> = dto.genres.into_iter().map(|g| g.name).collect();
        if let Some(t) = dto.r#type {
            genres.insert(0, t.name);
        }

        Ok(Work {
            url: dto.id.to_string(),
            title: dto.title,
            thumbnail_url: dto.poster.map(|p| Self::to_app_host(&p.medium)),
            author: dto.author.map(|a| a.name),
            artist: dto.artist.map(|a| a.name),
            description: dto.story,
            genres,
            status,
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let id = Self::extract_id(work_url);
        let mut chapters = Vec::new();
        for page in 1..=5u32 {
            let url = format!(
                "{}/series/{id}/chapters/?order_by=-order&page_size=200&page={page}",
                Self::API_URL
            );
            let resp =
                client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
            if resp.status >= 400 {
                return Err(ExtError::network(format!(
                    "MangaSwat chapters returned HTTP {}",
                    resp.status
                )));
            }
            let dto: ChapterListDto = serde_json::from_str(&resp.body)
                .map_err(|e| ExtError::parse(format!("MangaSwat chapters JSON error: {e}")))?;
            for c in dto.results {
                chapters.push(Chapter {
                    url: format!("/chapters/{}/{}/", c.id, c.slug),
                    chapter_number: parse_chapter_number(&c.chapter),
                    name: c.chapter,
                    scanlator: None,
                    date_text: c.created_at,
                    date_upload_ms: None,
                    locked: false,
                });
            }
            if dto.next.is_none() {
                break;
            }
        }
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let id = Self::extract_id(chapter_url);
        let url = format!("{}/chapters/{id}/", Self::API_URL);
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaSwat pages returned HTTP {}",
                resp.status
            )));
        }
        let mut dto: PageListDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaSwat pages JSON error: {e}")))?;
        dto.images.sort_by_key(|p| p.order);
        Ok(dto
            .images
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("https://{}/", Self::APP_HOST));
                Page {
                    index: i as u32,
                    image_url: Self::to_app_host(&p.image),
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct MangaListDto {
    #[serde(default)]
    results: Vec<MangaDto>,
    #[serde(default)]
    next: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MangaDto {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    serie_id: Option<i64>,
    title: String,
    #[serde(default)]
    poster: Option<PosterDto>,
}

#[derive(Debug, Deserialize)]
struct PosterDto {
    medium: String,
}

#[derive(Debug, Deserialize)]
struct StatusDto {
    id: i64,
}

#[derive(Debug, Deserialize)]
struct AttrDto {
    name: String,
}

#[derive(Debug, Deserialize)]
struct MangaDetailsDto {
    id: i64,
    title: String,
    #[serde(default)]
    poster: Option<PosterDto>,
    #[serde(default)]
    r#type: Option<AttrDto>,
    #[serde(default)]
    genres: Vec<AttrDto>,
    #[serde(default)]
    story: Option<String>,
    #[serde(default)]
    author: Option<AttrDto>,
    #[serde(default)]
    artist: Option<AttrDto>,
    #[serde(default)]
    status: Option<StatusDto>,
}

#[derive(Debug, Deserialize)]
struct ChapterListDto {
    #[serde(default)]
    results: Vec<ChapterDto>,
    #[serde(default)]
    next: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    id: i64,
    slug: String,
    chapter: String,
    #[serde(default)]
    created_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PageListDto {
    #[serde(default)]
    images: Vec<PageDto>,
}

#[derive(Debug, Deserialize)]
struct PageDto {
    image: String,
    #[serde(default)]
    order: i32,
}

export_source!(MangaSwat::new);
