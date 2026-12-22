use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus,
};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct GuyaConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
}

impl GuyaConfig {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        lang: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            lang: lang.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            version_code: 2,
            version: "0.1.0".to_string(),
            nsfw: false,
        }
    }
}

pub struct GuyaSource {
    config: GuyaConfig,
}

impl GuyaSource {
    pub fn new(config: GuyaConfig) -> Self {
        Self { config }
    }

    fn base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn fetch_all_series(
        &self,
        client: &dyn HttpClient,
        base_url: &str,
    ) -> Result<BTreeMap<String, SeriesDto>, ExtError> {
        let resp = client.execute(
            HttpRequest::get(format!("{base_url}/api/get_all_series/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Guya get_all_series returned HTTP {}",
                resp.status
            )));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("Guya series JSON error: {e}")))
    }

    fn fetch_series(
        &self,
        client: &dyn HttpClient,
        base_url: &str,
        slug: &str,
    ) -> Result<SeriesDetailsDto, ExtError> {
        let resp = client.execute(
            HttpRequest::get(format!("{base_url}/api/series/{slug}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Guya series returned HTTP {}",
                resp.status
            )));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("Guya details JSON error: {e}")))
    }

    fn cover_url(base_url: &str, cover: Option<String>) -> Option<String> {
        cover.map(|c| {
            if c.starts_with("http") {
                c
            } else {
                format!("{base_url}/{}", c.trim_start_matches('/'))
            }
        })
    }
}

impl Source for GuyaSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("guya".to_string()),
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let map = self.fetch_all_series(client, &base_url)?;
        let items = map
            .into_iter()
            .map(|(title, s)| Work {
                url: s.slug,
                title,
                thumbnail_url: Self::cover_url(&base_url, s.cover),
                author: s.author,
                artist: s.artist,
                description: s.description,
                genres: Vec::new(),
                status: WorkStatus::Unknown,
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn latest(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let map = self.fetch_all_series(client, &base_url)?;
        let mut entries: Vec<(String, SeriesDto)> = map.into_iter().collect();
        entries.sort_by(|a, b| b.1.last_updated.cmp(&a.1.last_updated));
        let items = entries
            .into_iter()
            .map(|(title, s)| Work {
                url: s.slug,
                title,
                thumbnail_url: Self::cover_url(&base_url, s.cover),
                author: s.author,
                artist: s.artist,
                description: s.description,
                genres: Vec::new(),
                status: WorkStatus::Unknown,
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let map = self.fetch_all_series(client, &base_url)?;
        let q = query.query.trim().to_lowercase();
        let items = map
            .into_iter()
            .filter(|(title, s)| {
                q.is_empty()
                    || title.to_lowercase().contains(&q)
                    || s.slug.to_lowercase().contains(&q)
            })
            .map(|(title, s)| Work {
                url: s.slug,
                title,
                thumbnail_url: Self::cover_url(&base_url, s.cover),
                author: s.author,
                artist: s.artist,
                description: s.description,
                genres: Vec::new(),
                status: WorkStatus::Unknown,
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let slug = work_url.trim_matches('/').rsplit('/').next().unwrap_or(work_url);
        let s = self.fetch_series(client, &base_url, slug)?;
        Ok(Work {
            url: s.slug,
            title: s.title,
            thumbnail_url: Self::cover_url(&base_url, s.cover),
            author: s.author,
            artist: s.artist,
            description: s.description,
            genres: Vec::new(),
            status: WorkStatus::Unknown,
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let base_url = self.base_url(client);
        let slug = work_url.trim_matches('/').rsplit('/').next().unwrap_or(work_url);
        let s = self.fetch_series(client, &base_url, slug)?;
        let mut chapters = Vec::new();
        for (ch_num, ch) in s.chapters {
            if let Some((group_id, _)) = ch.groups.iter().next() {
                let scanlator = s.groups.get(group_id).cloned();
                let date_upload_ms = ch
                    .release_date
                    .as_ref()
                    .and_then(|m| m.get(group_id))
                    .map(|ts| ts * 1000);
                let name = if ch.title.trim().is_empty() {
                    format!("Chapter {ch_num}")
                } else {
                    format!("{ch_num} - {}", ch.title)
                };
                chapters.push(Chapter {
                    url: format!("{}#{}#{}", s.slug, ch_num, group_id),
                    name,
                    chapter_number: ch_num.parse::<f32>().ok(),
                    scanlator,
                    date_text: None,
                    date_upload_ms,
                    locked: false,
                });
            }
        }
        chapters.sort_by(|a, b| {
            b.chapter_number
                .partial_cmp(&a.chapter_number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.base_url(client);
        let mut parts = chapter_url.splitn(3, '#');
        let slug = parts
            .next()
            .ok_or_else(|| ExtError::parse("Guya chapter_url missing slug"))?;
        let ch_num = parts
            .next()
            .ok_or_else(|| ExtError::parse("Guya chapter_url missing chapter number"))?;
        let group_id = parts
            .next()
            .ok_or_else(|| ExtError::parse("Guya chapter_url missing group id"))?;

        let s = self.fetch_series(client, &base_url, slug)?;
        let ch = s
            .chapters
            .get(ch_num)
            .ok_or_else(|| ExtError::parse("Guya chapter not found"))?;
        let files = ch
            .groups
            .get(group_id)
            .or_else(|| ch.groups.values().next())
            .ok_or_else(|| ExtError::parse("Guya group pages not found"))?;

        Ok(files
            .iter()
            .enumerate()
            .map(|(i, fname)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                Page {
                    index: i as u32,
                    image_url: format!(
                        "{base_url}/media/manga/{}/chapters/{}/{group_id}/{fname}",
                        s.slug, ch.folder
                    ),
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct SeriesDto {
    slug: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    cover: Option<String>,
    #[serde(default)]
    last_updated: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct SeriesDetailsDto {
    slug: String,
    title: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    cover: Option<String>,
    #[serde(default)]
    groups: BTreeMap<String, String>,
    #[serde(default)]
    chapters: BTreeMap<String, ChapterDto>,
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    #[serde(default)]
    title: String,
    folder: String,
    #[serde(default)]
    groups: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    release_date: Option<BTreeMap<String, i64>>,
}
