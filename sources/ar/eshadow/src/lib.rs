use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct EShadow;

impl EShadow {
    const BASE_URL: &'static str = "https://eshadow.net";

    pub fn new() -> Self {
        Self
    }

    fn fetch_list(
        &self,
        client: &dyn HttpClient,
        page: u32,
        query: Option<&str>,
    ) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let mut url = format!("{}/api/manga?page={page}", Self::BASE_URL);
        if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
            let encoded: String = url::form_urlencoded::byte_serialize(q.trim().as_bytes()).collect();
            url.push_str(&format!("&query={encoded}"));
        }
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "EShadow API returned HTTP {}",
                resp.status
            )));
        }
        let dto: MangaListDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("EShadow JSON error: {e}")))?;
        let has_next_page = dto.page * dto.limit < dto.total;
        let items = dto.data.into_iter().map(MangaDto::into_work).collect();
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn fetch_manga(&self, client: &dyn HttpClient, id: &str) -> Result<MangaDto, ExtError> {
        let resp = client.execute(
            HttpRequest::get(format!("{}/api/manga/{id}", Self::BASE_URL))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "EShadow details returned HTTP {}",
                resp.status
            )));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("EShadow details JSON error: {e}")))
    }
}

impl Source for EShadow {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.eshadow".to_string(),
            name: "EShadow".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 2,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: false,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_list(client, page, None)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.fetch_list(client, query.page, Some(&query.query))
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        Ok(self.fetch_manga(client, work_url)?.into_work())
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let manga = self.fetch_manga(client, work_url)?;
        let mut chapters: Vec<Chapter> = manga
            .chapters
            .into_iter()
            .filter_map(|c| {
                let ch_id = c.id?;
                let name = match c.title.as_deref().filter(|t| !t.trim().is_empty()) {
                    Some(t) => format!("الفصل {} - {t}", c.number),
                    None => format!("الفصل {}", c.number),
                };
                Some(Chapter {
                    // Encode manga_id#chapter_id so page_list can fetch images directly
                    url: format!("{work_url}#{ch_id}"),
                    name,
                    chapter_number: Some(c.number as f32),
                    scanlator: None,
                    date_text: c.published_at,
                    date_upload_ms: None,
                    locked: false,
                })
            })
            .collect();
        chapters.sort_by(|a, b| {
            b.chapter_number
                .partial_cmp(&a.chapter_number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let (manga_id, ch_id) = chapter_url
            .rsplit_once('#')
            .ok_or_else(|| ExtError::parse("EShadow chapter_url missing manga_id#chapter_id"))?;
        let manga = self.fetch_manga(client, manga_id)?;
        let ch = manga
            .chapters
            .into_iter()
            .find(|c| c.id.as_deref() == Some(ch_id))
            .ok_or_else(|| ExtError::parse("EShadow chapter not found"))?;
        Ok(ch
            .images
            .into_iter()
            .enumerate()
            .map(|(i, image_url)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url,
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct MangaListDto {
    #[serde(default)]
    data: Vec<MangaDto>,
    #[serde(default)]
    limit: u32,
    #[serde(default)]
    page: u32,
    #[serde(default)]
    total: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaDto {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    cover_image: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    chapters: Vec<ChapterDto>,
}

impl MangaDto {
    fn into_work(self) -> Work {
        let status = match self.status.as_deref() {
            Some("ONGOING") => WorkStatus::Ongoing,
            Some("COMPLETED") => WorkStatus::Completed,
            Some("HIATUS") => WorkStatus::Hiatus,
            _ => WorkStatus::Unknown,
        };
        Work {
            url: self.id,
            title: self.title,
            thumbnail_url: self.cover_image,
            author: self.author,
            artist: None,
            description: self.description,
            genres: Vec::new(),
            status,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterDto {
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    number: i32,
    #[serde(default)]
    images: Vec<String>,
    #[serde(default)]
    published_at: Option<String>,
}

export_source!(EShadow::new);
