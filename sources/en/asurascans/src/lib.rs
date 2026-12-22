use manhwa_ext_sdk::html::{parse_iso_date_ms, selector};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub struct AsuraScans;

impl AsuraScans {
    const BASE_URL: &'static str = "https://asurascans.com";
    const API_URL: &'static str = "https://api.asurascans.com/api";
    const PER_PAGE: u32 = 20;

    pub fn new() -> Self {
        Self
    }

    fn base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| Self::BASE_URL.to_string())
    }

    fn api_url(&self, base_url: &str) -> String {
        if base_url == Self::BASE_URL {
            Self::API_URL.to_string()
        } else {
            format!("{}/api", base_url.replacen("://", "://api.", 1))
        }
    }

    fn fetch_series(
        &self,
        client: &dyn HttpClient,
        page: u32,
        search: &str,
        sort: &str,
    ) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let api_url = self.api_url(&base_url);
        let page = page.max(1);
        let offset = (page - 1) * Self::PER_PAGE;
        let mut url = format!(
            "{api_url}/series?offset={offset}&limit={}&sort={sort}",
            Self::PER_PAGE
        );
        if !search.trim().is_empty() {
            let encoded: String =
                url::form_urlencoded::byte_serialize(search.trim().as_bytes()).collect();
            url.push_str(&format!("&search={encoded}"));
        }
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("Referer", format!("{base_url}/")),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AsuraScans API returned HTTP {}",
                resp.status
            )));
        }
        let dto: DataDto<Vec<MangaDto>> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("AsuraScans list JSON error: {e}")))?;

        let items = dto
            .data
            .unwrap_or_default()
            .into_iter()
            .map(|m| {
                let work_url = if m.public_url.starts_with("http") {
                    m.public_url
                } else {
                    format!("{base_url}{}", m.public_url)
                };
                Work {
                    url: work_url,
                    title: m.title,
                    thumbnail_url: m.cover.or(m.cover_url),
                    ..Default::default()
                }
            })
            .collect();
        let has_next_page = dto.meta.map(|m| m.has_more).unwrap_or(false);
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn unwrap_astro(val: Value) -> Value {
        match val {
            Value::Array(arr) => {
                if arr.is_empty() {
                    Value::Null
                } else if arr.len() == 1 && arr[0].is_i64() {
                    Value::Null
                } else if arr.len() == 2 && arr[0].is_i64() {
                    Self::unwrap_astro(arr[1].clone())
                } else {
                    Value::Array(arr.into_iter().map(Self::unwrap_astro).collect())
                }
            }
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| (k, Self::unwrap_astro(v)))
                    .collect(),
            ),
            other => other,
        }
    }

    fn extract_astro_prop<T: for<'de> Deserialize<'de>>(
        doc: &Html,
        keys: &[&str],
    ) -> Result<T, ExtError> {
        let css: String = keys.iter().map(|k| format!("[props*={k}]")).collect();
        let sel = selector(&css).ok_or_else(|| ExtError::parse("invalid astro selector"))?;
        let prop = doc
            .select(&sel)
            .next()
            .and_then(|el| el.value().attr("props"))
            .ok_or_else(|| ExtError::parse(format!("Astro prop not found for {:?}", keys)))?;
        let raw: Value = serde_json::from_str(prop)
            .map_err(|e| ExtError::parse(format!("Astro prop JSON error: {e}")))?;
        let unwrapped = Self::unwrap_astro(raw);
        serde_json::from_value(unwrapped)
            .map_err(|e| ExtError::parse(format!("Astro prop decode error: {e}")))
    }

    fn full_work_url(base_url: &str, work_url: &str) -> String {
        if work_url.starts_with("http") {
            work_url.to_string()
        } else if work_url.starts_with('/') {
            format!("{base_url}{work_url}")
        } else {
            format!("{base_url}/comics/{work_url}")
        }
    }
}

impl Source for AsuraScans {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "en.asurascans".to_string(),
            name: "Asura Scans".to_string(),
            lang: "en".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 72,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_series(client, page, "", "popular")
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_series(client, page, "", "latest")
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.fetch_series(client, query.page, &query.query, "popular")
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let full_url = Self::full_work_url(&base_url, work_url);
        let resp = client.execute(
            HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AsuraScans details returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let dto: MangaDetailsDto = Self::extract_astro_prop(&doc, &["title", "description"])?;

        let status = match dto.status.as_deref().map(|s| s.to_lowercase()).as_deref() {
            Some("ongoing") => WorkStatus::Ongoing,
            Some("completed") => WorkStatus::Completed,
            Some("hiatus") => WorkStatus::Hiatus,
            Some("dropped" | "axed") => WorkStatus::Cancelled,
            _ => WorkStatus::Unknown,
        };
        let description = dto.description.map(|html| {
            let frag = Html::parse_fragment(&html);
            frag.root_element()
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        });
        let genres = dto
            .genres
            .unwrap_or_default()
            .into_iter()
            .map(|g| g.name)
            .collect();

        Ok(Work {
            url: full_url,
            title: dto.title,
            thumbnail_url: dto.cover_url,
            author: dto.author,
            artist: dto.artist,
            description,
            genres,
            status,
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let base_url = self.base_url(client);
        let full_url = Self::full_work_url(&base_url, work_url);
        let resp = client.execute(
            HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AsuraScans chapters returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let slug = full_url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();
        let dto: ChapterListDto = Self::extract_astro_prop(&doc, &["chapters"])?;

        let chapters = dto
            .chapters
            .unwrap_or_default()
            .into_iter()
            .filter(|c| !c.is_premium.unwrap_or(false) && !c.is_locked.unwrap_or(false))
            .map(|c| {
                let num_str = if c.number.fract() == 0.0 {
                    format!("{}", c.number as i64)
                } else {
                    format!("{}", c.number)
                };
                let name = match c.title.as_deref().filter(|s| !s.trim().is_empty()) {
                    Some(t) => format!("Chapter {num_str} - {t}"),
                    None => format!("Chapter {num_str}"),
                };
                let date_upload_ms = c.created_at.as_deref().and_then(parse_iso_date_ms);
                Chapter {
                    url: format!("{base_url}/comics/{slug}/chapter/{num_str}"),
                    name,
                    chapter_number: Some(c.number),
                    scanlator: None,
                    date_text: c.created_at,
                    date_upload_ms,
                    locked: false,
                }
            })
            .collect();
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.base_url(client);
        let full_url = Self::full_work_url(&base_url, chapter_url);
        let resp = client.execute(
            HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "AsuraScans pages returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let dto: PageListDto = Self::extract_astro_prop(&doc, &["pages"])?;
        Ok(dto
            .pages
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url: p.url,
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct DataDto<T> {
    data: Option<T>,
    meta: Option<MetaDto>,
}

#[derive(Debug, Deserialize)]
struct MetaDto {
    #[serde(default)]
    has_more: bool,
}

#[derive(Debug, Deserialize)]
struct MangaDto {
    public_url: String,
    title: String,
    #[serde(default)]
    cover: Option<String>,
    #[serde(rename = "coverUrl", default)]
    cover_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaDetailsDto {
    title: String,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    genres: Option<Vec<GenreDto>>,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GenreDto {
    name: String,
}

#[derive(Debug, Deserialize)]
struct ChapterListDto {
    chapters: Option<Vec<ChapterDto>>,
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    number: f32,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    is_premium: Option<bool>,
    #[serde(default)]
    is_locked: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct PageListDto {
    #[serde(default)]
    pages: Vec<PageDto>,
}

#[derive(Debug, Deserialize)]
struct PageDto {
    url: String,
}

export_source!(AsuraScans::new);
