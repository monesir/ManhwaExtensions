use manhwa_ext_sdk::html::{
    extract_image_url, resolve_url, select_el_attr, select_el_text, selector,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub struct RocksManga;

const DEFAULT_BASE_URL: &str = "https://rocksmanga.com";

#[derive(Debug, Deserialize)]
struct DetailsDto {
    manga: MangaDto,
}

#[derive(Debug, Deserialize)]
struct MangaDto {
    title: String,
    synopsis: Option<String>,
    cover_url: Option<String>,
    status: Option<String>,
    #[serde(default)]
    authors: Vec<NameDto>,
    #[serde(default)]
    artists: Vec<NameDto>,
    #[serde(default)]
    genres: Vec<NameDto>,
    slug: String,
}

#[derive(Debug, Deserialize)]
struct NameDto {
    name: String,
}

#[derive(Debug, Deserialize)]
struct ChapterListDto {
    #[serde(rename = "mangaSlug")]
    manga_slug: String,
    chapters: Vec<ChapterDto>,
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    id: i64,
    number: Value,
    title: Option<String>,
    created_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ReaderDto {
    chapter: ReaderChapterDto,
}

#[derive(Debug, Deserialize)]
struct ReaderChapterDto {
    pages: Vec<String>,
}

/// Extract JSON objects from Next.js App Router `self.__next_f.push([1, "..."])` scripts
/// (and `__NEXT_DATA__` if present) and search recursively for the first object matching `pred`.
fn find_nextjs_object<F>(html: &str, pred: &F) -> Option<Value>
where
    F: Fn(&serde_json::Map<String, Value>) -> bool,
{
    let doc = Html::parse_document(html);
    let script_sel = selector("script")?;

    let mut payloads = Vec::new();
    for script in doc.select(&script_sel) {
        let text: String = script.text().collect();
        if text.trim().is_empty() {
            continue;
        }
        if script.value().attr("id") == Some("__NEXT_DATA__") {
            if let Ok(val) = serde_json::from_str::<Value>(&text)
                && let Some(found) = walk_find(&val, pred)
            {
                return Some(found);
            }
            continue;
        }
        if text.contains("__next_f.push(") {
            extract_rsc_strings(&text, &mut payloads);
        }
    }

    let combined = payloads.concat();
    for line in combined.lines() {
        let trimmed = line.trim();
        // RSC chunk lines look like `1a:["$","$L1b",null,{...}]` or `5:{...}`
        if let Some(colon) = trimmed.find(':') {
            let after = trimmed[colon + 1..].trim();
            if (after.starts_with('{') || after.starts_with('['))
                && let Ok(val) = serde_json::from_str::<Value>(after)
                && let Some(found) = walk_find(&val, pred)
            {
                return Some(found);
            }
        }
    }
    None
}

fn extract_rsc_strings(script: &str, out: &mut Vec<String>) {
    let mut rest = script;
    let needle = "__next_f.push(";
    while let Some(idx) = rest.find(needle) {
        let after = &rest[idx + needle.len()..];
        let mut de = serde_json::Deserializer::from_str(after).into_iter::<Value>();
        if let Some(Ok(Value::Array(arr))) = de.next()
            && arr.len() >= 2
            && let Some(s) = arr[1].as_str()
        {
            out.push(s.to_string());
        }
        rest = &rest[idx + needle.len()..];
    }
}

fn walk_find<F>(val: &Value, pred: &F) -> Option<Value>
where
    F: Fn(&serde_json::Map<String, Value>) -> bool,
{
    match val {
        Value::Object(map) => {
            if pred(map) {
                return Some(val.clone());
            }
            for v in map.values() {
                if let Some(found) = walk_find(v, pred) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = walk_find(v, pred) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

impl RocksManga {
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

    fn api_url(base_url: &str) -> String {
        base_url.replacen("://", "://api.", 1)
    }

    fn browse(
        &self,
        client: &dyn HttpClient,
        page: u32,
        sort: Option<&str>,
        query: &str,
    ) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let mut params = Vec::new();
        if page > 1 {
            params.push(format!("page={page}"));
        }
        if let Some(s) = sort
            && !s.is_empty()
        {
            params.push(format!("sort={s}"));
        }
        if !query.trim().is_empty() {
            let encoded: String =
                url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
            params.push(format!("search={encoded}"));
        }
        let url = if params.is_empty() {
            format!("{base_url}/browse")
        } else {
            format!("{base_url}/browse?{}", params.join("&"))
        };

        let resp =
            client.execute(HttpRequest::get(&url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "RocksManga browse returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let unit_sel = selector(".catalog-grid-compact .unit, main .unit")
            .ok_or_else(|| ExtError::parse("invalid RocksManga unit selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for unit in doc.select(&unit_sel) {
            let Some(href) = select_el_attr(unit, ".info > a[href]", "href")
                .or_else(|| select_el_attr(unit, "a[href]", "href"))
            else {
                continue;
            };
            let full_url = resolve_url(&base_url, &href).unwrap_or(href);
            if !seen.insert(full_url.clone()) {
                continue;
            }
            let Some(title) = select_el_text(unit, ".info > a[href]")
                .or_else(|| select_el_text(unit, "a[href]"))
            else {
                continue;
            };
            let thumbnail_url = unit
                .select(&img_sel)
                .next()
                .and_then(|img| extract_image_url(img, &base_url));
            items.push(Work {
                url: full_url,
                title,
                thumbnail_url,
                ..Default::default()
            });
        }
        let has_next_page = selector("li.page-item > a.page-link[rel=next]")
            .is_some_and(|s| doc.select(&s).next().is_some());
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }
}

impl Source for RocksManga {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.rocksmanga".to_string(),
            name: "Rocks Manga".to_string(),
            lang: "ar".to_string(),
            base_url: DEFAULT_BASE_URL.to_string(),
            version_code: 61,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.browse(client, page, Some("most_viewed"), "")
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.browse(client, page, None, "")
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.browse(client, query.page, None, &query.query)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let api_url = Self::api_url(&base_url);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "RocksManga details returned HTTP {}",
                resp.status
            )));
        }

        let obj = find_nextjs_object(&resp.body, &|m| {
            m.contains_key("readHref") && m.contains_key("manga")
        })
        .ok_or_else(|| ExtError::parse("RocksManga Next.js details payload not found"))?;
        let details: DetailsDto = serde_json::from_value(obj)
            .map_err(|e| ExtError::parse(format!("RocksManga details decode error: {e}")))?;
        let m = details.manga;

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
        let genres = m.genres.into_iter().map(|g| g.name).collect();
        let thumbnail_url = m.cover_url.map(|c| {
            if c.starts_with("http") {
                c
            } else {
                format!("{api_url}{c}")
            }
        });
        let status = match m.status.as_deref() {
            Some("RELEASING") => WorkStatus::Ongoing,
            Some("COMPLETED") => WorkStatus::Completed,
            Some("CANCELED") => WorkStatus::Cancelled,
            Some("ON_HOLD") => WorkStatus::Hiatus,
            _ => WorkStatus::Unknown,
        };

        Ok(Work {
            url: format!("{base_url}/manga/{}", m.slug),
            title: m.title,
            thumbnail_url,
            author,
            artist,
            description: m.synopsis.filter(|s| !s.trim().is_empty()),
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
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "RocksManga chapters returned HTTP {}",
                resp.status
            )));
        }

        let obj = find_nextjs_object(&resp.body, &|m| {
            m.contains_key("mangaSlug") && m.contains_key("chapters")
        })
        .ok_or_else(|| ExtError::parse("RocksManga Next.js chapters payload not found"))?;
        let mut list: ChapterListDto = serde_json::from_value(obj)
            .map_err(|e| ExtError::parse(format!("RocksManga chapters decode error: {e}")))?;

        list.chapters.sort_by(|a, b| b.id.cmp(&a.id));
        let chapters = list
            .chapters
            .into_iter()
            .map(|ch| {
                let num_str = value_to_string(&ch.number);
                let name = match ch.title.as_deref().map(str::trim) {
                    Some(t) if !t.is_empty() => format!("الفصل {num_str} - {t}"),
                    _ => format!("الفصل {num_str}"),
                };
                Chapter {
                    url: format!("{base_url}/manga/{}/chapter/{num_str}", list.manga_slug),
                    name,
                    chapter_number: num_str.parse::<f32>().ok(),
                    scanlator: None,
                    date_text: ch.created_at,
                    date_upload_ms: None,
                    locked: false,
                }
            })
            .collect();
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.base_url(client);
        let api_url = Self::api_url(&base_url);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "RocksManga pages returned HTTP {}",
                resp.status
            )));
        }

        let obj = find_nextjs_object(&resp.body, &|m| {
            m.contains_key("chapter")
                && m.contains_key("manga")
                && m.get("chapter")
                    .and_then(|c| c.get("pages"))
                    .and_then(|p| p.as_array())
                    .is_some()
        })
        .ok_or_else(|| ExtError::parse("RocksManga Next.js reader payload not found"))?;
        let reader: ReaderDto = serde_json::from_value(obj)
            .map_err(|e| ExtError::parse(format!("RocksManga reader decode error: {e}")))?;

        let pages = reader
            .chapter
            .pages
            .into_iter()
            .enumerate()
            .map(|(idx, path)| {
                let image_url = if path.starts_with("http") {
                    path
                } else {
                    format!("{api_url}{path}")
                };
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                Page {
                    index: idx as u32,
                    image_url,
                    headers,
                }
            })
            .collect();
        Ok(pages)
    }
}

export_source!(RocksManga::new);
