use manhwa_ext_sdk::html::parse_iso_date_ms;
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct DespairManga;

impl DespairManga {
    const BASE_URL: &'static str = "https://despair-world.com";
    const ANON_KEY: &'static str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoiYW5vbiIsImlzcyI6InN1cGFiYXNlIiwiaWF0IjoxNzkwMzczMDE4LCJleHAiOjE5NDgwNTMwMTh9.xYgAlC_9SuUCdzdff6wBYGWzYFmAI9apP_mk4DCPaVI";
    const WORK_COLUMNS: &'static str =
        "id,slug,title_ar,title_en,cover_url,genres,synopsis,status,author_or_studio";
    const PAGE_SIZE: u32 = 24;

    pub fn new() -> Self {
        Self
    }

    fn api_get(&self, client: &dyn HttpClient, url: &str) -> Result<String, ExtError> {
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("apikey", Self::ANON_KEY)
                .header("Authorization", format!("Bearer {}", Self::ANON_KEY))
                .header("Referer", format!("{}/", Self::BASE_URL)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "DespairManga API returned HTTP {}",
                resp.status
            )));
        }
        Ok(resp.body)
    }

    fn get_works(
        &self,
        client: &dyn HttpClient,
        page: u32,
        order: &str,
        extra_filter: Option<&str>,
    ) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let offset = (page - 1) * Self::PAGE_SIZE;
        let mut url = format!(
            "{}/supabase-api/rest/v1/manga_works?select={}&order={order}&limit={}&offset={offset}",
            Self::BASE_URL,
            Self::WORK_COLUMNS,
            Self::PAGE_SIZE
        );
        if let Some(f) = extra_filter {
            url.push('&');
            url.push_str(f);
        }
        let body = self.api_get(client, &url)?;
        let works: Vec<WorkDto> = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("DespairManga JSON error: {e}")))?;
        let has_next_page = works.len() == Self::PAGE_SIZE as usize;
        Ok(PagedWorks {
            items: works.into_iter().map(WorkDto::into_work).collect(),
            has_next_page,
        })
    }

    fn fetch_work_by_slug(&self, client: &dyn HttpClient, slug: &str) -> Result<WorkDto, ExtError> {
        let encoded: String = url::form_urlencoded::byte_serialize(slug.as_bytes()).collect();
        let url = format!(
            "{}/supabase-api/rest/v1/manga_works?select={}&slug=eq.{encoded}&limit=1",
            Self::BASE_URL,
            Self::WORK_COLUMNS
        );
        let body = self.api_get(client, &url)?;
        let works: Vec<WorkDto> = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("DespairManga details JSON error: {e}")))?;
        works
            .into_iter()
            .next()
            .ok_or_else(|| ExtError::parse("DespairManga work not found"))
    }
}

impl Source for DespairManga {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.despairmanga".to_string(),
            name: "Despair Manga".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 3,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.get_works(client, page, "views_count.desc", None)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.get_works(client, page, "updated_at.desc", None)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let q = query.query.trim();
        if q.is_empty() {
            return self.popular(client, query.page);
        }
        let or_val = format!("(title_ar.ilike.*{q}*,title_en.ilike.*{q}*)");
        let encoded: String = url::form_urlencoded::byte_serialize(or_val.as_bytes()).collect();
        self.get_works(
            client,
            query.page,
            "views_count.desc",
            Some(&format!("or={encoded}")),
        )
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let slug = work_url.split('#').next().unwrap_or(work_url);
        let slug = slug.trim_matches('/').rsplit('/').next().unwrap_or(slug);
        Ok(self.fetch_work_by_slug(client, slug)?.into_work())
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let (slug_part, maybe_id) = match work_url.rsplit_once('#') {
            Some((s, id)) => (s, Some(id.to_string())),
            None => (work_url, None),
        };
        let work_id = match maybe_id {
            Some(id) => id,
            None => {
                let slug = slug_part.trim_matches('/').rsplit('/').next().unwrap_or(slug_part);
                self.fetch_work_by_slug(client, slug)?.id
            }
        };
        let url = format!(
            "{}/supabase-api/rest/v1/chapters?select=id,chapter_number,title,is_free,created_at&work_id=eq.{work_id}&order=chapter_number.desc,id.desc",
            Self::BASE_URL
        );
        let body = self.api_get(client, &url)?;
        let rows: Vec<ChapterDto> = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("DespairManga chapters JSON error: {e}")))?;
        let show_locked = client
            .get_setting("show_locked_chapters")
            .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
        Ok(rows
            .into_iter()
            .filter(|c| show_locked || c.is_free != Some(false))
            .map(|c| {
                let num = c.chapter_number as f32;
                let num_str = if num.fract() == 0.0 {
                    format!("{}", num as i64)
                } else {
                    format!("{num}")
                };
                let name = c
                    .title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| format!("الفصل {num_str}"));
                let date_upload_ms = c.created_at.as_deref().and_then(parse_iso_date_ms);
                Chapter {
                    url: c.id,
                    name,
                    chapter_number: Some(num),
                    scanlator: None,
                    date_text: c.created_at,
                    date_upload_ms,
                    locked: c.is_free == Some(false),
                }
            })
            .collect())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let ch_id = chapter_url.trim();
        let url = format!(
            "{}/supabase-api/rest/v1/chapters?select=pages&id=eq.{ch_id}",
            Self::BASE_URL
        );
        let body = self.api_get(client, &url)?;
        let rows: Vec<PagesDto> = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("DespairManga pages JSON error: {e}")))?;
        let pages = rows
            .into_iter()
            .next()
            .and_then(|r| r.pages)
            .unwrap_or_default();
        Ok(pages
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
struct WorkDto {
    id: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    title_ar: Option<String>,
    #[serde(default)]
    title_en: Option<String>,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    genres: Option<Vec<String>>,
    #[serde(default)]
    synopsis: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    author_or_studio: Option<String>,
}

impl WorkDto {
    fn into_work(self) -> Work {
        let slug = self
            .slug
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.id.clone());
        let title = self
            .title_ar
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.title_en.filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| slug.clone());
        let status = match self.status.as_deref() {
            Some("مستمر") => WorkStatus::Ongoing,
            Some("مكتمل") => WorkStatus::Completed,
            _ => WorkStatus::Unknown,
        };
        Work {
            url: format!("{slug}#{}", self.id),
            title,
            thumbnail_url: self.cover_url,
            author: self.author_or_studio.filter(|s| !s.trim().is_empty()),
            artist: None,
            description: self.synopsis,
            genres: self.genres.unwrap_or_default(),
            status,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    id: String,
    chapter_number: f64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    is_free: Option<bool>,
    #[serde(default)]
    created_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PagesDto {
    #[serde(default)]
    pages: Option<Vec<String>>,
}

export_source!(DespairManga::new);
