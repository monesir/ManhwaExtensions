use manhwa_ext_sdk::html::{parse_chapter_number, resolve_url, select_text, selector};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use url::Url;

pub struct MangaOrigin;

const DEFAULT_BASE_URL: &str = "https://teammangaorigin.blogspot.com";
const READER_HOST: &str = "mangaoriginread.blogspot.com";
const READER_URL: &str = "https://mangaoriginread.blogspot.com";
const SERIES_SENTENCE: &str = "جميع الفصول";
const SERIES_SUFFIX: &str = "- القصة";
const GENRES_HEADING: &str = "التصنيف:";
const STORY_HEADING: &str = "القصة:";
const PAGE_SIZE: usize = 25;
const CHAPTER_PAGE_SIZE: usize = 50;

#[derive(Debug, Deserialize)]
struct FeedResponse {
    feed: Feed,
}

#[derive(Debug, Deserialize)]
struct Feed {
    #[serde(rename = "openSearch$totalResults")]
    total_results: Option<TextDto>,
    #[serde(default)]
    entry: Vec<EntryDto>,
}

#[derive(Debug, Deserialize)]
struct EntryDto {
    title: TextDto,
    published: Option<TextDto>,
    #[serde(default)]
    link: Vec<LinkDto>,
    #[serde(default)]
    category: Vec<CategoryDto>,
    #[serde(rename = "content")]
    body: Option<TextDto>,
    #[serde(rename = "media$thumbnail")]
    thumbnail: Option<ThumbnailDto>,
}

#[derive(Debug, Deserialize)]
struct TextDto {
    #[serde(rename = "$t")]
    t: String,
}

#[derive(Debug, Deserialize)]
struct LinkDto {
    rel: String,
    href: String,
}

#[derive(Debug, Deserialize)]
struct CategoryDto {
    term: String,
}

#[derive(Debug, Deserialize)]
struct ThumbnailDto {
    url: String,
}

fn has_arabic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
}

/// Upgrade Blogger image URL size segment/suffix to `s0` (original size).
fn to_original_size(raw: &str) -> String {
    let mut url = raw.to_string();
    // Replace `/s72-c/` or `/w400-h300/` before the last path segment with `/s0/`
    if let Some(last_slash) = url.rfind('/') {
        let prefix = &url[..last_slash];
        if let Some(prev_slash) = prefix.rfind('/') {
            let seg = &prefix[prev_slash + 1..];
            if seg.len() >= 2
                && matches!(seg.as_bytes()[0], b's' | b'w' | b'h')
                && seg.as_bytes()[1].is_ascii_digit()
            {
                url = format!("{}/s0{}", &url[..prev_slash], &url[last_slash..]);
            }
        }
    }
    // Replace trailing `=s72-c` / `=w400` with `=s0`
    if let Some(eq_idx) = url.rfind('=') {
        let suffix = &url[eq_idx + 1..];
        if suffix.len() >= 2
            && !suffix.contains('/')
            && matches!(suffix.as_bytes()[0], b's' | b'w' | b'h')
            && suffix.as_bytes()[1].is_ascii_digit()
        {
            url = format!("{}=s0", &url[..eq_idx]);
        }
    }
    url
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

fn encode_query(val: &str) -> String {
    url::form_urlencoded::byte_serialize(val.as_bytes()).collect()
}

fn encode_path_segment(val: &str) -> String {
    url::form_urlencoded::byte_serialize(val.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

impl EntryDto {
    fn alternate_href(&self) -> Option<&str> {
        self.link
            .iter()
            .find(|l| l.rel == "alternate")
            .map(|l| l.href.as_str())
    }

    fn path(&self) -> Option<String> {
        self.alternate_href().map(extract_path)
    }

    fn is_series(&self) -> bool {
        self.title.t.trim().ends_with(SERIES_SUFFIX)
    }

    fn series_label(&self) -> Option<&str> {
        self.category
            .iter()
            .map(|c| c.term.as_str())
            .find(|t| !has_arabic(t))
    }

    fn to_work(&self, base_url: &str) -> Option<Work> {
        let path = self.path()?;
        let full_url = resolve_url(base_url, &path).unwrap_or(path);
        let title = self
            .title
            .t
            .trim()
            .strip_suffix(SERIES_SUFFIX)
            .unwrap_or(self.title.t.trim())
            .trim()
            .to_string();
        let thumbnail_url = self.thumbnail.as_ref().map(|t| to_original_size(&t.url));
        let series_lbl = self.series_label();
        let genres = self
            .category
            .iter()
            .map(|c| c.term.clone())
            .filter(|t| Some(t.as_str()) != series_lbl)
            .collect();

        Some(Work {
            url: full_url,
            title,
            thumbnail_url,
            genres,
            status: WorkStatus::Unknown,
            ..Default::default()
        })
    }

    fn to_detailed_work(&self, base_url: &str) -> Option<Work> {
        let mut work = self.to_work(base_url)?;
        if let Some(html) = self.body.as_ref().map(|b| b.t.as_str()) {
            let doc = Html::parse_fragment(html);
            let full_text: String = doc.root_element().text().collect::<Vec<_>>().join(" ");
            let chapters_link = select_text(&doc, "a[href*='/search/label/']");
            if let Some((_, after_story)) = full_text.split_once(STORY_HEADING) {
                let story = match chapters_link.as_deref() {
                    Some(link_text) if !link_text.is_empty() => after_story
                        .split_once(link_text)
                        .map(|(s, _)| s)
                        .unwrap_or(after_story),
                    _ => after_story,
                };
                let cleaned = story.split_whitespace().collect::<Vec<_>>().join(" ");
                if !cleaned.is_empty() {
                    work.description = Some(cleaned);
                }
            } else if let Some((_, after_genres)) = full_text.split_once(GENRES_HEADING) {
                let cleaned = after_genres.split_whitespace().collect::<Vec<_>>().join(" ");
                if !cleaned.is_empty() {
                    work.description = Some(cleaned);
                }
            }
            if let Some(img_sel) = selector("img")
                && let Some(img) = doc.select(&img_sel).next()
                && let Some(src) = img.value().attr("src")
                && !src.trim().is_empty()
            {
                let abs = resolve_url(base_url, src).unwrap_or_else(|| src.to_string());
                work.thumbnail_url = Some(to_original_size(&abs));
            }
        }
        Some(work)
    }

    fn to_chapter(&self) -> Option<Chapter> {
        let path = self.path()?;
        let url = format!("{READER_URL}{path}");
        let name = self.title.t.trim().to_string();
        let chapter_number = parse_chapter_number(&name);
        let date_text = self.published.as_ref().map(|p| p.t.clone());
        Some(Chapter {
            url,
            name,
            chapter_number,
            scanlator: None,
            date_text,
            date_upload_ms: None,
            locked: false,
        })
    }
}

impl MangaOrigin {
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

    fn fetch_feed(&self, client: &dyn HttpClient, url: &str) -> Result<FeedResponse, ExtError> {
        let resp = client.execute(
            HttpRequest::get(url).header("Accept", "application/json, text/plain, */*"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaOrigin feed returned HTTP {} for {}",
                resp.status, url
            )));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaOrigin JSON parse error: {e}")))
    }

    fn find_entry(
        &self,
        client: &dyn HttpClient,
        blog_url: &str,
        path: &str,
        projection: &str,
    ) -> Result<Option<EntryDto>, ExtError> {
        let url = format!(
            "{blog_url}/feeds/posts/{projection}?alt=json&path={}",
            encode_query(path)
        );
        let resp = client.execute(
            HttpRequest::get(&url).header("Accept", "application/json, text/plain, */*"),
        )?;
        if resp.status == 404 {
            return Ok(None);
        }
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaOrigin entry returned HTTP {} for {}",
                resp.status, url
            )));
        }
        let feed: FeedResponse = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaOrigin entry JSON error: {e}")))?;
        Ok(feed.feed.entry.into_iter().next())
    }

    fn extract_reader_paths(html: &str) -> Vec<String> {
        let mut paths = Vec::new();
        let needle = READER_HOST;
        let mut rest = html;
        while let Some(idx) = rest.find(needle) {
            let after_host = &rest[idx + needle.len()..];
            if after_host.starts_with('/') {
                let end = after_host
                    .find(|c: char| matches!(c, '"' | '\'' | '?' | '#' | '<' | '>' | ' ' | '\\'))
                    .unwrap_or(after_host.len());
                let path = &after_host[..end];
                if path.ends_with(".html") && path.len() > 10 {
                    paths.push(path.to_string());
                }
            }
            rest = &rest[idx + needle.len()..];
        }
        paths
    }

    fn resolve_reader_label(
        &self,
        client: &dyn HttpClient,
        base_url: &str,
        series_label: &str,
    ) -> Result<Option<String>, ExtError> {
        let url = format!(
            "{base_url}/feeds/posts/default/-/{}?alt=json&max-results=25",
            encode_path_segment(series_label)
        );
        let feed = self.fetch_feed(client, &url)?;
        let mut seen = HashSet::new();
        let mut reader_paths = Vec::new();
        for entry in &feed.feed.entry {
            if let Some(html) = entry.body.as_ref().map(|b| b.t.as_str()) {
                for path in Self::extract_reader_paths(html) {
                    if seen.insert(path.clone()) {
                        reader_paths.push(path);
                    }
                }
            }
        }
        for path in reader_paths.into_iter().take(5) {
            if let Ok(Some(entry)) = self.find_entry(client, READER_URL, &path, "summary")
                && let Some(lbl) = entry.series_label()
            {
                return Ok(Some(lbl.to_string()));
            }
        }
        // Fallback: try the same label directly on reader blog
        Ok(Some(series_label.to_string()))
    }
}

impl Source for MangaOrigin {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangaorigin".to_string(),
            name: "Manga Origin".to_string(),
            lang: "ar".to_string(),
            base_url: DEFAULT_BASE_URL.to_string(),
            version_code: 1,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: false,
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
        self.popular(client, page)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let q = if query.query.trim().is_empty() {
            format!("\"{SERIES_SENTENCE}\"")
        } else {
            format!("\"{SERIES_SENTENCE}\" {}", query.query.trim())
        };
        let start_index = (query.page.saturating_sub(1) as usize) * PAGE_SIZE + 1;
        let url = format!(
            "{base_url}/feeds/posts/summary?alt=json&q={}&start-index={start_index}&max-results={}",
            encode_query(&q),
            PAGE_SIZE + 1
        );
        let feed = self.fetch_feed(client, &url)?;
        let has_next_page = feed.feed.entry.len() > PAGE_SIZE;
        let items = feed
            .feed
            .entry
            .into_iter()
            .take(PAGE_SIZE)
            .filter(EntryDto::is_series)
            .filter_map(|e| e.to_work(&base_url))
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let path = extract_path(work_url);
        let entry = self
            .find_entry(client, &base_url, &path, "default")?
            .ok_or_else(|| ExtError::parse("MangaOrigin series post not found"))?;
        entry
            .to_detailed_work(&base_url)
            .ok_or_else(|| ExtError::parse("Failed to parse MangaOrigin series details"))
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let base_url = self.base_url(client);
        let path = extract_path(work_url);
        let entry = self
            .find_entry(client, &base_url, &path, "default")?
            .ok_or_else(|| ExtError::parse("MangaOrigin series post not found"))?;
        let Some(series_label) = entry.series_label() else {
            return Ok(Vec::new());
        };
        let Some(reader_label) = self.resolve_reader_label(client, &base_url, series_label)? else {
            return Ok(Vec::new());
        };

        let first_url = format!(
            "{READER_URL}/feeds/posts/summary/-/{}?alt=json&start-index=1&max-results={CHAPTER_PAGE_SIZE}",
            encode_path_segment(&reader_label)
        );
        let first = self.fetch_feed(client, &first_url)?;
        let total = first
            .feed
            .total_results
            .as_ref()
            .and_then(|t| t.t.parse::<usize>().ok())
            .unwrap_or(first.feed.entry.len());

        let mut chapters: Vec<Chapter> = first
            .feed
            .entry
            .iter()
            .filter_map(EntryDto::to_chapter)
            .collect();

        let mut start = CHAPTER_PAGE_SIZE + 1;
        let max_pages = 5;
        let mut page_count = 1;
        while start <= total && page_count < max_pages {
            let page_url = format!(
                "{READER_URL}/feeds/posts/summary/-/{}?alt=json&start-index={start}&max-results={CHAPTER_PAGE_SIZE}",
                encode_path_segment(&reader_label)
            );
            if let Ok(feed) = self.fetch_feed(client, &page_url) {
                if feed.feed.entry.is_empty() {
                    break;
                }
                chapters.extend(feed.feed.entry.iter().filter_map(EntryDto::to_chapter));
            } else {
                break;
            }
            start += CHAPTER_PAGE_SIZE;
            page_count += 1;
        }
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let path = extract_path(chapter_url);
        let entry = self
            .find_entry(client, READER_URL, &path, "default")?
            .ok_or_else(|| ExtError::parse("MangaOrigin chapter post not found"))?;
        let html = entry
            .body
            .as_ref()
            .map(|b| b.t.as_str())
            .ok_or_else(|| ExtError::parse("MangaOrigin chapter has no HTML content"))?;

        let doc = Html::parse_fragment(html);
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;
        let mut pages = Vec::new();
        for (idx, img) in doc.select(&img_sel).enumerate() {
            if let Some(src) = img
                .value()
                .attr("src")
                .or_else(|| img.value().attr("data-src"))
                && !src.trim().is_empty()
            {
                let abs = resolve_url(READER_URL, src).unwrap_or_else(|| src.to_string());
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{READER_URL}/"));
                pages.push(Page {
                    index: idx as u32,
                    image_url: to_original_size(&abs),
                    headers,
                });
            }
        }
        Ok(pages)
    }
}

export_source!(MangaOrigin::new);
