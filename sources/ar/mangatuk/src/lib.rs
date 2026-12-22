use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct MangaTuk;

impl MangaTuk {
    const BASE_URL: &'static str = "https://mangatuk.com";
    const API_URL: &'static str = "https://api.mangatuk.com/api";
    const PAGE_SIZE: u32 = 30;

    pub fn new() -> Self {
        Self
    }

    fn fetch_search(
        &self,
        client: &dyn HttpClient,
        page: u32,
        query: &str,
        sort: &str,
    ) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let offset = (page - 1) * Self::PAGE_SIZE;
        let mut url = format!(
            "{}/catalog/search?sort={sort}&limit={}&offset={offset}",
            Self::API_URL,
            Self::PAGE_SIZE
        );
        if !query.trim().is_empty() {
            let encoded: String =
                url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
            url.push_str(&format!("&q={encoded}"));
        }
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("Referer", format!("{}/", Self::BASE_URL)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTuk API returned HTTP {}",
                resp.status
            )));
        }
        let dto: SeriesListDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTuk JSON error: {e}")))?;
        let has_next_page = (page * Self::PAGE_SIZE) < dto.total;
        let items = dto.data.into_iter().map(SeriesDto::into_work).collect();
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn fetch_series(&self, client: &dyn HttpClient, id: &str) -> Result<SeriesDto, ExtError> {
        let resp = client.execute(
            HttpRequest::get(format!("{}/catalog/series/{id}", Self::API_URL))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTuk series returned HTTP {}",
                resp.status
            )));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTuk series JSON error: {e}")))
    }
}

impl Source for MangaTuk {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangatuk".to_string(),
            name: "MangaTuk".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 1,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_search(client, page, "", "popular")
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_search(client, page, "", "latest_updates")
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.fetch_search(client, query.page, &query.query, "popular")
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        Ok(self.fetch_series(client, work_url)?.into_work())
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let series = self.fetch_series(client, work_url)?;
        let mut chapters: Vec<Chapter> = series
            .chapters
            .into_iter()
            .filter(|c| !c.coin_access.as_ref().is_some_and(|a| a.locked))
            .map(|c| {
                let name = match c.title.as_deref().filter(|t| !t.trim().is_empty()) {
                    Some(t) => format!("الفصل {} - {t}", c.number),
                    None => format!("الفصل {}", c.number),
                };
                Chapter {
                    url: c.id,
                    chapter_number: c.number.parse::<f32>().ok(),
                    name,
                    scanlator: None,
                    date_text: c.published_at,
                    date_upload_ms: None,
                    locked: false,
                }
            })
            .collect();
        chapters.reverse();
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let url = format!("{}/catalog/chapters/{chapter_url}/pages", Self::API_URL);
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTuk pages returned HTTP {}",
                resp.status
            )));
        }
        let pages: Vec<PageDto> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTuk pages JSON error: {e}")))?;
        Ok(pages
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url: p.image_url,
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct SeriesListDto {
    #[serde(default)]
    data: Vec<SeriesDto>,
    #[serde(default)]
    total: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesDto {
    id: String,
    title: String,
    #[serde(default)]
    cover_image: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    r#type: Option<String>,
    #[serde(default)]
    genres: Vec<GenreDto>,
    #[serde(default)]
    chapters: Vec<ChapterDto>,
}

impl SeriesDto {
    fn into_work(self) -> Work {
        let status = match self.status.as_deref() {
            Some("ongoing") => WorkStatus::Ongoing,
            Some("completed") => WorkStatus::Completed,
            Some("hiatus") => WorkStatus::Hiatus,
            Some("cancelled") => WorkStatus::Cancelled,
            _ => WorkStatus::Unknown,
        };
        let mut genres: Vec<String> = self.genres.into_iter().map(|g| g.name).collect();
        if let Some(t) = self.r#type {
            genres.insert(0, t);
        }
        Work {
            url: self.id,
            title: self.title,
            thumbnail_url: self.cover_image,
            author: self.author,
            artist: None,
            description: self.description,
            genres,
            status,
        }
    }
}

#[derive(Debug, Deserialize)]
struct GenreDto {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterDto {
    id: String,
    number: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    coin_access: Option<CoinAccessDto>,
}

#[derive(Debug, Deserialize)]
struct CoinAccessDto {
    #[serde(default)]
    locked: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageDto {
    image_url: String,
}

export_source!(MangaTuk::new);
