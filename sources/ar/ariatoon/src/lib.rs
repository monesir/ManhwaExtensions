use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct AriaToon;

impl AriaToon {
    const BASE_URL: &'static str = "https://ariatoon.com";
    const API_URL: &'static str = "https://api.ariatoon.com/v1";
    const CDN_URL: &'static str = "https://api.ariatoon.com/uploads";

    pub fn new() -> Self {
        Self
    }

    fn fetch_page(&self, client: &dyn HttpClient, url: &str) -> Result<PagedWorks, ExtError> {
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("Referer", format!("{}/", Self::BASE_URL)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AriaToon API returned HTTP {}",
                resp.status
            )));
        }
        let dto: PaginatedDto<MangaDto> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("AriaToon JSON error: {e}")))?;
        let data = dto.data.unwrap_or_default();
        let has_next_page = data.len() == 20;
        let items = data.into_iter().map(MangaDto::into_work).collect();
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }
}

impl Source for AriaToon {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.ariatoon".to_string(),
            name: "AriaToon".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 2,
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
        self.fetch_page(
            client,
            &format!("{}/feed/mangas/popular?page={page}&limit=20", Self::API_URL),
        )
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        self.fetch_page(
            client,
            &format!("{}/mangas?page={page}&limit=20", Self::API_URL),
        )
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let page = query.page.max(1);
        if query.query.trim().is_empty() {
            return self.latest(client, page);
        }
        let encoded: String =
            url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
        self.fetch_page(
            client,
            &format!(
                "{}/mangas/search?page={page}&limit=20&search={encoded}",
                Self::API_URL
            ),
        )
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let id = work_url.trim_matches('/').rsplit('/').next().unwrap_or(work_url);
        let resp = client.execute(
            HttpRequest::get(format!("{}/mangas/{id}", Self::API_URL))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AriaToon details returned HTTP {}",
                resp.status
            )));
        }
        let dto: ItemDto<MangaDto> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("AriaToon details JSON error: {e}")))?;
        Ok(dto.data.into_work())
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let id = work_url.trim_matches('/').rsplit('/').next().unwrap_or(work_url);
        let url = format!(
            "{}/mangas/{id}/episodes?direction=desc&publishStatus=published&limit=100&page=1",
            Self::API_URL
        );
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AriaToon chapters returned HTTP {}",
                resp.status
            )));
        }
        let dto: PaginatedDto<ChapterDto> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("AriaToon chapters JSON error: {e}")))?;
        Ok(dto
            .data
            .unwrap_or_default()
            .into_iter()
            .map(|c| {
                let name = match (c.number, c.title.as_deref().filter(|s| !s.trim().is_empty())) {
                    (Some(n), Some(t)) => format!("الفصل {} - {t}", format_num(n)),
                    (Some(n), None) => format!("الفصل {}", format_num(n)),
                    (None, Some(t)) => t.to_string(),
                    (None, None) => "الفصل".to_string(),
                };
                Chapter {
                    url: format!("{}/episodes/{}", c.manga_id, c.id),
                    name,
                    chapter_number: c.number,
                    scanlator: None,
                    date_text: c.created_at,
                    date_upload_ms: None,
                    locked: false,
                }
            })
            .collect())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let (manga_id, ep_id) = chapter_url
            .split_once("/episodes/")
            .ok_or_else(|| ExtError::parse("AriaToon chapter_url missing /episodes/"))?;
        let url = format!("{}/mangas/{manga_id}/episodes/{ep_id}", Self::API_URL);
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AriaToon pages returned HTTP {}",
                resp.status
            )));
        }
        let dto: ItemDto<EpisodeDetailsDto> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("AriaToon pages JSON error: {e}")))?;
        Ok(dto
            .data
            .images
            .into_iter()
            .enumerate()
            .map(|(i, img)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url: format!("{}/{img}", Self::CDN_URL),
                    headers,
                }
            })
            .collect())
    }
}

fn format_num(n: f32) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

#[derive(Debug, Deserialize)]
struct PaginatedDto<T> {
    data: Option<Vec<T>>,
}

#[derive(Debug, Deserialize)]
struct ItemDto<T> {
    data: T,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaDto {
    id: String,
    title: String,
    #[serde(default)]
    cover_path: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

impl MangaDto {
    fn into_work(self) -> Work {
        let status = match self.status.as_deref() {
            Some("ongoing") => WorkStatus::Ongoing,
            Some("completed") => WorkStatus::Completed,
            Some("hiatus") => WorkStatus::Hiatus,
            _ => WorkStatus::Unknown,
        };
        Work {
            url: self.id,
            title: self.title,
            thumbnail_url: self
                .cover_path
                .map(|p| format!("{}/{p}", AriaToon::CDN_URL)),
            author: self.author,
            artist: None,
            description: self.summary,
            genres: Vec::new(),
            status,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterDto {
    id: String,
    #[serde(rename = "mangaID")]
    manga_id: String,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    number: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct EpisodeDetailsDto {
    #[serde(default)]
    images: Vec<String>,
}

export_source!(AriaToon::new);
