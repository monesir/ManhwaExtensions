use manhwa_ext_sdk::html::resolve_url;
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct MangaAR;

impl MangaAR {
    const BASE_URL: &'static str = "https://mangaar.com";
    const API_URL: &'static str = "https://mangaar.com/api";

    pub fn new() -> Self {
        Self
    }

    fn get_json(&self, client: &dyn HttpClient, url: &str) -> Result<String, ExtError> {
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("Referer", format!("{}/", Self::BASE_URL)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaAR API returned HTTP {}",
                resp.status
            )));
        }
        Ok(resp.body)
    }
}

impl Source for MangaAR {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangaar".to_string(),
            name: "MangaAR".to_string(),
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

    fn popular(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let body = self.get_json(client, &format!("{}/public/trending", Self::API_URL))?;
        let dto: TrendingDto = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("MangaAR trending JSON error: {e}")))?;
        let mut items = Vec::new();
        for m in dto.popular.into_iter().chain(dto.trending.into_iter()) {
            let id = m.id.to_string();
            if !items.iter().any(|w: &Work| w.url == id) {
                items.push(m.into_work());
            }
        }
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn latest(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let body = self.get_json(
            client,
            &format!("{}/public/recent-chapters?limit=30&mode=diverse", Self::API_URL),
        )?;
        let dto: RecentChaptersDto = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("MangaAR latest JSON error: {e}")))?;
        let mut items = Vec::new();
        for c in dto.chapters {
            let id = c.manga_id.to_string();
            if !items.iter().any(|w: &Work| w.url == id) {
                items.push(Work {
                    url: id,
                    title: c.manga_title,
                    thumbnail_url: c
                        .cover_url
                        .and_then(|u| resolve_url(Self::BASE_URL, &u)),
                    ..Default::default()
                });
            }
        }
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let page = query.page.max(1);
        let mut url = format!("{}/public/manga?page={page}&page_size=36", Self::API_URL);
        if !query.query.trim().is_empty() {
            let encoded: String =
                url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
            url.push_str(&format!("&q={encoded}"));
        }
        let body = self.get_json(client, &url)?;
        let dto: MangaListDto = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("MangaAR search JSON error: {e}")))?;
        Ok(PagedWorks {
            items: dto.manga.into_iter().map(MangaDto::into_work).collect(),
            has_next_page: dto.has_more,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let body = self.get_json(
            client,
            &format!("{}/public/manga/{work_url}", Self::API_URL),
        )?;
        let dto: MangaDetailsDto = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("MangaAR details JSON error: {e}")))?;
        let status = match dto.status_ar.as_deref() {
            Some("مستمر") => WorkStatus::Ongoing,
            Some("مكتمل") => WorkStatus::Completed,
            Some("متوقف") => WorkStatus::Hiatus,
            Some("ملغي") => WorkStatus::Cancelled,
            _ => WorkStatus::Unknown,
        };
        let genres = dto
            .genre
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Ok(Work {
            url: dto.id.to_string(),
            title: dto.title,
            thumbnail_url: dto.cover_url.and_then(|u| resolve_url(Self::BASE_URL, &u)),
            author: dto.author.filter(|s| !s.trim().is_empty()),
            artist: dto.artist.filter(|s| !s.trim().is_empty()),
            description: dto.description_ar,
            genres,
            status,
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let body = self.get_json(
            client,
            &format!("{}/public/manga/{work_url}/chapters", Self::API_URL),
        )?;
        let dto: ChapterListDto = serde_json::from_str(&body)
            .map_err(|e| ExtError::parse(format!("MangaAR chapters JSON error: {e}")))?;
        let mut chapters: Vec<ChapterDto> = dto.chapters;
        chapters.sort_by(|a, b| {
            b.episode_number
                .partial_cmp(&a.episode_number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(chapters
            .into_iter()
            .map(|c| {
                let num_str = if c.episode_number.fract() == 0.0 {
                    format!("{}", c.episode_number as i64)
                } else {
                    format!("{}", c.episode_number)
                };
                let name = match c
                    .title
                    .as_deref()
                    .filter(|t| !t.trim().is_empty() && *t != format!("الفصل {num_str}"))
                {
                    Some(t) => format!("الفصل {num_str} - {t}"),
                    None => format!("الفصل {num_str}"),
                };
                let ch_url = match c.mangadex_chapter_id.filter(|s| !s.is_empty()) {
                    Some(md_id) => format!("md:{md_id}"),
                    None => format!("local:{work_url}:{num_str}"),
                };
                Chapter {
                    url: ch_url,
                    name,
                    chapter_number: Some(c.episode_number),
                    scanlator: None,
                    date_text: c.publish_date,
                    date_upload_ms: None,
                    locked: false,
                }
            })
            .collect())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let raw_urls: Vec<String> = if let Some(md_id) = chapter_url.strip_prefix("md:") {
            let body = self.get_json(
                client,
                &format!("{}/public/chapter-by-id/{md_id}/pages", Self::API_URL),
            )?;
            let dto: ProxyPagesDto = serde_json::from_str(&body)
                .map_err(|e| ExtError::parse(format!("MangaAR proxy pages JSON error: {e}")))?;
            dto.pages.into_iter().map(|p| p.url).collect()
        } else if let Some(rest) = chapter_url.strip_prefix("local:") {
            let (manga_id, num) = rest
                .split_once(':')
                .ok_or_else(|| ExtError::parse("invalid MangaAR local chapter url"))?;
            let body = self.get_json(
                client,
                &format!("{}/chapters/by-manga/{manga_id}/{num}/pages", Self::API_URL),
            )?;
            let dto: LocalPagesDto = serde_json::from_str(&body)
                .map_err(|e| ExtError::parse(format!("MangaAR local pages JSON error: {e}")))?;
            dto.pages
        } else {
            return Err(ExtError::parse("unknown MangaAR chapter url format"));
        };

        Ok(raw_urls
            .into_iter()
            .enumerate()
            .map(|(i, path)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url: resolve_url(Self::BASE_URL, &path).unwrap_or(path),
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct TrendingDto {
    #[serde(default)]
    popular: Vec<MangaDto>,
    #[serde(default)]
    trending: Vec<MangaDto>,
}

#[derive(Debug, Deserialize)]
struct MangaListDto {
    #[serde(default)]
    manga: Vec<MangaDto>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Debug, Deserialize)]
struct MangaDto {
    id: i64,
    title: String,
    #[serde(default)]
    cover_url: Option<String>,
}

impl MangaDto {
    fn into_work(self) -> Work {
        Work {
            url: self.id.to_string(),
            title: self.title,
            thumbnail_url: self
                .cover_url
                .and_then(|u| resolve_url(MangaAR::BASE_URL, &u)),
            ..Default::default()
        }
    }
}

#[derive(Debug, Deserialize)]
struct RecentChaptersDto {
    #[serde(default)]
    chapters: Vec<RecentChapterDto>,
}

#[derive(Debug, Deserialize)]
struct RecentChapterDto {
    manga_id: i64,
    manga_title: String,
    #[serde(default)]
    cover_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MangaDetailsDto {
    id: i64,
    title: String,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    description_ar: Option<String>,
    #[serde(default)]
    genre: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    status_ar: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChapterListDto {
    #[serde(default)]
    chapters: Vec<ChapterDto>,
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    episode_number: f32,
    #[serde(default)]
    mangadex_chapter_id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    publish_date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LocalPagesDto {
    #[serde(default)]
    pages: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ProxyPagesDto {
    #[serde(default)]
    pages: Vec<ProxyPageDto>,
}

#[derive(Debug, Deserialize)]
struct ProxyPageDto {
    url: String,
}

export_source!(MangaAR::new);
