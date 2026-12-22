use aes::Aes256;
use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use url::Url;

type Aes256CbcDec = cbc::Decryptor<Aes256>;

pub struct MangaTales;

const DEFAULT_BASE_URL: &str = "https://www.mangatales.com";
const CDN_URL: &str = "https://media.mangatales.com";

#[derive(Debug, Deserialize)]
struct EncryptedResponse {
    data: String,
}

#[derive(Debug, Deserialize)]
struct LatestChaptersDto {
    releases: Vec<LatestReleaseDto>,
}

#[derive(Debug, Deserialize)]
struct LatestReleaseDto {
    manga: BrowseManga,
}

#[derive(Debug, Deserialize)]
struct SearchMangaDto {
    mangas: Vec<BrowseManga>,
}

#[derive(Debug, Deserialize)]
struct BrowseManga {
    id: i64,
    title: String,
    cover: Option<String>,
    #[serde(default)]
    is_novel: bool,
}

#[derive(Debug, Deserialize)]
struct MangaDto {
    #[serde(rename = "mangaData")]
    manga_data: MangaDetail,
    #[serde(rename = "mangaReleases", default)]
    manga_releases: Vec<ChapterRelease>,
}

#[derive(Debug, Deserialize)]
struct MangaDetail {
    id: i64,
    cover: Option<String>,
    title: String,
    summary: Option<String>,
    #[serde(default)]
    artists: Vec<NameDto>,
    #[serde(default)]
    authors: Vec<NameDto>,
    #[serde(default)]
    story_status: i32,
    #[serde(rename = "type")]
    manga_type: Option<TypeDto>,
    #[serde(default)]
    categories: Vec<NameDto>,
}

#[derive(Debug, Deserialize)]
struct NameDto {
    name: String,
}

#[derive(Debug, Deserialize)]
struct TypeDto {
    name: String,
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChapterRelease {
    id: i64,
    chapter: Value,
    #[serde(default)]
    title: String,
    #[serde(default)]
    team_name: String,
    #[serde(default)]
    created_at: String,
}

#[derive(Debug, Deserialize)]
struct ReleaseDto {
    hq_pages: String,
}

#[derive(Debug, Serialize)]
struct SearchPayload<'a> {
    oneshot: OneShot,
    title: &'a str,
    page: u32,
    manga_types: IncludeExclude,
    story_status: IncludeExclude,
    translation_status: IncludeExclude,
    categories: IncludeExclude,
    chapters: MinMax,
    dates: StartEnd,
}

#[derive(Debug, Serialize)]
struct OneShot {
    value: bool,
}

#[derive(Debug, Serialize)]
struct IncludeExclude {
    include: Vec<Option<String>>,
    exclude: Vec<Option<String>>,
}

#[derive(Debug, Serialize)]
struct MinMax {
    min: &'static str,
    max: &'static str,
}

#[derive(Debug, Serialize)]
struct StartEnd {
    start: &'static str,
    end: &'static str,
}

fn decrypt_response(data: &str) -> Result<String, ExtError> {
    let parts: Vec<&str> = data.split('|').collect();
    if parts.len() < 4 {
        return Err(ExtError::parse(
            "MangaTales encrypted response missing pipe-delimited segments",
        ));
    }
    let key = Sha256::digest(parts[3].as_bytes());
    let iv = BASE64
        .decode(parts[2].trim())
        .map_err(|e| ExtError::parse(format!("MangaTales IV base64 decode error: {e}")))?;
    let mut buf = BASE64
        .decode(parts[0].trim())
        .map_err(|e| ExtError::parse(format!("MangaTales ciphertext base64 decode error: {e}")))?;

    let decryptor = Aes256CbcDec::new_from_slices(&key, &iv)
        .map_err(|e| ExtError::parse(format!("MangaTales AES init error: {e}")))?;
    let pt = decryptor
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|e| ExtError::parse(format!("MangaTales AES decrypt error: {e}")))?;
    String::from_utf8(pt.to_vec())
        .map_err(|e| ExtError::parse(format!("MangaTales decrypted UTF-8 error: {e}")))
}

fn create_thumbnail(manga_id: i64, cover: &str) -> String {
    format!("{CDN_URL}/uploads/manga/cover/{manga_id}/large_{cover}")
}

fn value_to_f32(v: &Value) -> Option<f32> {
    match v {
        Value::Number(n) => n.as_f64().map(|f| f as f32),
        Value::String(s) => s.trim().parse::<f32>().ok(),
        _ => None,
    }
}

fn extract_path(raw: &str) -> String {
    if let Ok(parsed) = Url::parse(raw) {
        parsed.path().to_string()
    } else if raw.starts_with('/') {
        raw.split(['?', '#']).next().unwrap_or(raw).to_string()
    } else {
        format!("/{}", raw.split(['?', '#']).next().unwrap_or(raw))
    }
}

impl MangaTales {
    pub fn new() -> Self {
        Self
    }

    fn base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
    }

    fn browse_to_work(base_url: &str, m: BrowseManga) -> Work {
        let thumbnail_url = m.cover.as_deref().map(|c| create_thumbnail(m.id, c));
        Work {
            url: format!("{base_url}/mangas/{}", m.id),
            title: m.title,
            thumbnail_url,
            ..Default::default()
        }
    }

    fn fetch_manga_dto(
        &self,
        client: &dyn HttpClient,
        base_url: &str,
        work_url: &str,
    ) -> Result<MangaDto, ExtError> {
        let path = extract_path(work_url);
        let api_url = format!("{base_url}/api{path}");
        let resp = client.execute(
            HttpRequest::get(&api_url)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTales details returned HTTP {} for {}",
                resp.status, api_url
            )));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTales details JSON error: {e}")))
    }
}

impl Source for MangaTales {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangatales".to_string(),
            name: "Manga Tales".to_string(),
            lang: "ar".to_string(),
            base_url: DEFAULT_BASE_URL.to_string(),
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
        self.search(
            client,
            &SearchQuery {
                query: String::new(),
                page,
                filters: BTreeMap::new(),
            },
        )
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let url = format!("{base_url}/api/releases?page={page}");
        let resp = client.execute(
            HttpRequest::get(&url)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTales latest returned HTTP {}",
                resp.status
            )));
        }
        let dto: LatestChaptersDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTales latest JSON error: {e}")))?;

        let non_novel: Vec<BrowseManga> = dto
            .releases
            .into_iter()
            .map(|r| r.manga)
            .filter(|m| !m.is_novel)
            .collect();
        let has_next_page = non_novel.len() >= 30;
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for m in non_novel {
            if seen.insert(m.id) {
                items.push(Self::browse_to_work(&base_url, m));
            }
        }
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let payload = SearchPayload {
            oneshot: OneShot { value: false },
            title: query.query.trim(),
            page: query.page,
            manga_types: IncludeExclude {
                include: vec![Some("1".to_string()), Some("2".to_string())],
                exclude: vec![],
            },
            story_status: IncludeExclude {
                include: vec![],
                exclude: vec![],
            },
            translation_status: IncludeExclude {
                include: vec![],
                exclude: vec![Some("3".to_string())],
            },
            categories: IncludeExclude {
                include: vec![None],
                exclude: vec![],
            },
            chapters: MinMax { min: "", max: "" },
            dates: StartEnd { start: "", end: "" },
        };
        let body = serde_json::to_string(&payload)
            .map_err(|e| ExtError::parse(format!("MangaTales payload serialize error: {e}")))?;
        let url = format!("{base_url}/api/mangas/search");
        let resp = client.execute(
            HttpRequest::post_json(&url, body)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTales search returned HTTP {}",
                resp.status
            )));
        }
        let enc: EncryptedResponse = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTales encrypted wrapper error: {e}")))?;
        let decrypted = decrypt_response(&enc.data)?;
        let dto: SearchMangaDto = serde_json::from_str(&decrypted)
            .map_err(|e| ExtError::parse(format!("MangaTales decrypted JSON error: {e}")))?;
        let has_next_page = dto.mangas.len() == 50;
        let items = dto
            .mangas
            .into_iter()
            .filter(|m| !m.is_novel)
            .map(|m| Self::browse_to_work(&base_url, m))
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let dto = self.fetch_manga_dto(client, &base_url, work_url)?;
        let m = dto.manga_data;

        let thumbnail_url = m.cover.as_deref().map(|c| create_thumbnail(m.id, c));
        let author = {
            let s = m
                .authors
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            if s.is_empty() { None } else { Some(s) }
        };
        let artist = {
            let s = m
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            if s.is_empty() { None } else { Some(s) }
        };
        let status = match m.story_status {
            2 => WorkStatus::Ongoing,
            3 => WorkStatus::Completed,
            _ => WorkStatus::Unknown,
        };
        let mut genres = Vec::new();
        if let Some(t) = m.manga_type {
            if let Some(title) = t.title {
                genres.push(title);
            }
            genres.push(t.name);
        }
        genres.extend(m.categories.into_iter().map(|c| c.name));

        Ok(Work {
            url: format!("{base_url}/mangas/{}", m.id),
            title: m.title,
            thumbnail_url,
            author,
            artist,
            description: m.summary.filter(|s| !s.trim().is_empty()),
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
        let dto = self.fetch_manga_dto(client, &base_url, work_url)?;

        let mut chapters: Vec<Chapter> = dto
            .manga_releases
            .into_iter()
            .map(|r| {
                let ch_num = value_to_f32(&r.chapter);
                let num_label = match ch_num {
                    Some(n) if n.fract() == 0.0 => format!("{}", n as i64),
                    Some(n) => format!("{n}"),
                    None => r.chapter.to_string(),
                };
                let name = if r.title.trim().is_empty() {
                    format!("الفصل {num_label}")
                } else {
                    format!("الفصل {num_label} - {}", r.title.trim())
                };
                Chapter {
                    url: format!("{base_url}/r/{}", r.id),
                    name,
                    chapter_number: ch_num,
                    scanlator: if r.team_name.trim().is_empty() {
                        None
                    } else {
                        Some(r.team_name)
                    },
                    date_text: if r.created_at.trim().is_empty() {
                        None
                    } else {
                        Some(r.created_at)
                    },
                    date_upload_ms: None,
                    locked: false,
                }
            })
            .collect();

        chapters.sort_by(|a, b| {
            b.chapter_number
                .unwrap_or(-1.0)
                .partial_cmp(&a.chapter_number.unwrap_or(-1.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.base_url(client);
        let release_id = chapter_url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(chapter_url);
        let api_url = format!("{base_url}/api/releases/{release_id}");
        let resp = client.execute(
            HttpRequest::get(&api_url)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTales pages returned HTTP {} for {}",
                resp.status, api_url
            )));
        }
        let dto: ReleaseDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTales pages JSON error: {e}")))?;

        let pages = dto
            .hq_pages
            .split('\n')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .enumerate()
            .map(|(idx, path)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                Page {
                    index: idx as u32,
                    image_url: format!("{CDN_URL}/uploads/releases/{path}"),
                    headers,
                }
            })
            .collect();
        Ok(pages)
    }
}

export_source!(MangaTales::new);
