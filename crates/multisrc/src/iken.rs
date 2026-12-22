use manhwa_ext_sdk::html::{extract_image_url, parse_iso_date_ms, resolve_url, selector};
use manhwa_ext_sdk::{
    Chapter, ExtError, FilterOption, FilterSpec, HttpClient, HttpRequest, Page, PagedWorks,
    SearchQuery, Source, SourceManifest, Work, WorkStatus,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct IkenConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub api_url: Option<String>,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
    pub per_page: u32,
    pub sort_pages_by_filename: bool,
    pub hide_novels_listed_as_comics: bool,
}

impl IkenConfig {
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
            api_url: None,
            version_code: 1,
            version: "0.1.0".to_string(),
            nsfw: false,
            per_page: 18,
            sort_pages_by_filename: false,
            hide_novels_listed_as_comics: false,
        }
    }
}

pub struct IkenSource {
    config: IkenConfig,
}

impl IkenSource {
    pub fn new(config: IkenConfig) -> Self {
        Self { config }
    }

    fn effective_base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn effective_api_url(&self, client: &dyn HttpClient) -> String {
        if let Some(custom) = &self.config.api_url {
            return custom.trim_end_matches('/').to_string();
        }
        let base = self.effective_base_url(client);
        base.replacen("https://", "https://api.", 1)
    }

    fn fetch_query(
        &self,
        client: &dyn HttpClient,
        page: u32,
        search_term: &str,
        order_by: &str,
    ) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        let api_url = self.effective_api_url(client);
        let page = page.max(1);
        let encoded: String =
            url::form_urlencoded::byte_serialize(search_term.trim().as_bytes()).collect();
        let url = format!(
            "{api_url}/api/query?page={page}&perPage={}&searchTerm={encoded}&orderBy={order_by}&orderDirection=desc",
            self.config.per_page
        );
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Iken query returned HTTP {}",
                resp.status
            )));
        }
        let data: SearchResponse = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("Iken search JSON error: {e}")))?;

        let items = data
            .posts
            .into_iter()
            .filter(|p| !p.is_novel())
            .map(|p| p.into_work(&base_url))
            .collect();
        let has_next_page = data.total_count > (page * self.config.per_page) as usize;
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn extract_slug_and_id(work_url: &str) -> (String, Option<String>) {
        if let Some((left, id)) = work_url.rsplit_once('#') {
            let slug = left
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(left)
                .to_string();
            return (slug, Some(id.to_string()));
        }
        let slug = work_url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(work_url)
            .to_string();
        (slug, None)
    }

    fn fetch_post(&self, client: &dyn HttpClient, slug: &str) -> Result<MangaDto, ExtError> {
        let base_url = self.effective_base_url(client);
        let api_url = self.effective_api_url(client);
        let encoded: String = url::form_urlencoded::byte_serialize(slug.as_bytes()).collect();
        let url = format!("{api_url}/api/post?postSlug={encoded}");
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Iken post returned HTTP {}",
                resp.status
            )));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("Iken post JSON error: {e}")))
    }
}

impl Source for IkenSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("iken".to_string()),
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_query(client, page, "", "totalViews")
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_query(client, page, "", "lastChapterAddedAt")
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let order_by = match query.filters.get("sort").map(String::as_str) {
            Some("lastChapterAddedAt") => "lastChapterAddedAt",
            Some("createdAt") => "createdAt",
            _ => "totalViews",
        };
        self.fetch_query(client, query.page, &query.query, order_by)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.effective_base_url(client);
        let (slug, _) = Self::extract_slug_and_id(work_url);
        let dto = self.fetch_post(client, &slug)?;
        Ok(dto.post.into_work(&base_url))
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let base_url = self.effective_base_url(client);
        let api_url = self.effective_api_url(client);
        let (slug, maybe_id) = Self::extract_slug_and_id(work_url);
        let dto = self.fetch_post(client, &slug)?;
        let post_id = maybe_id.unwrap_or_else(|| dto.post.id.to_string());

        let mut raw_chapters = dto.post.chapters;
        if dto
            .total_chapter_count
            .is_some_and(|total| total > raw_chapters.len())
            || raw_chapters.is_empty()
        {
            let url = format!("{api_url}/api/chapters?postId={post_id}");
            if let Ok(resp) = client.execute(
                HttpRequest::get(url)
                    .header("Referer", format!("{base_url}/"))
                    .header("Accept", "application/json"),
            ) && resp.status < 400
                && let Ok(ch_dto) = serde_json::from_str::<ChapterDto>(&resp.body)
                && ch_dto.post.chapters.len() >= raw_chapters.len()
            {
                raw_chapters = ch_dto.post.chapters;
            }
        }

        let show_locked = client
            .get_setting("show_locked_chapters")
            .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
        let chapters = raw_chapters
            .into_iter()
            .filter(|c| show_locked || !c.is_locked())
            .map(|c| c.into_chapter(&base_url, &slug))
            .collect();
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.effective_base_url(client);
        let api_url = self.effective_api_url(client);
        let chapter_id = chapter_url
            .rsplit_once('#')
            .map(|(_, id)| id)
            .ok_or_else(|| ExtError::parse("Iken chapter URL missing #<id>"))?;

        let url = format!("{api_url}/api/chapter?chapterId={chapter_id}");
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status == 401 || resp.status == 403 {
            // Newer Iken sites (e.g. Azora, VortexScans) require opening the chapter HTML page
            // directly instead of calling `/api/chapter` anonymously.
            return self.page_list_from_html(client, &base_url, chapter_url);
        }
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Iken chapter returned HTTP {}",
                resp.status
            )));
        }
        let dto: PageResponse = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("Iken page JSON error: {e}")))?;

        let mut images = dto.chapter.images;
        if self.config.sort_pages_by_filename {
            images.sort_by_key(|p| {
                let fname = p.url.rsplit('/').next().unwrap_or("");
                fname
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u32>()
                    .unwrap_or(u32::MAX)
            });
        } else {
            images.sort_by_key(|p| p.order.unwrap_or(i32::MAX));
        }

        let pages = images
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                Page {
                    index: i as u32,
                    image_url: p.url.replace(' ', "%20"),
                    headers,
                }
            })
            .collect();
        Ok(pages)
    }

    fn filter_list(&self) -> Vec<FilterSpec> {
        vec![FilterSpec::Sort {
            id: "sort".to_string(),
            name: "Sort by".to_string(),
            options: vec![
                FilterOption { value: "totalViews".to_string(), label: "Popular".to_string() },
                FilterOption { value: "lastChapterAddedAt".to_string(), label: "Latest Update".to_string() },
                FilterOption { value: "createdAt".to_string(), label: "Newest".to_string() },
            ],
            default: "totalViews".to_string(),
        }]
    }
}

impl IkenSource {
    fn page_list_from_html(
        &self,
        client: &dyn HttpClient,
        base_url: &str,
        chapter_url: &str,
    ) -> Result<Vec<Page>, ExtError> {
        let html_url = chapter_url.split('#').next().unwrap_or(chapter_url);
        let full_url = resolve_url(base_url, html_url).unwrap_or_else(|| html_url.to_string());
        let resp = client.execute(
            HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Iken chapter HTML returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;

        let mut urls = Vec::new();
        // Primary: Iken Next.js reader tags chapter images with `alt="... Page N"`
        for img in doc.select(&img_sel) {
            let alt = img.value().attr("alt").unwrap_or("");
            if alt.to_ascii_lowercase().contains("page ")
                && let Some(src) = extract_image_url(img, base_url)
                && !urls.contains(&src)
            {
                urls.push(src);
            }
        }
        // Fallback: reader images inside storage/WP-manga/series paths, excluding UI/blur/emotes
        if urls.is_empty() {
            for img in doc.select(&img_sel) {
                let class = img.value().attr("class").unwrap_or("");
                if class.contains("blur-") || class.contains("h-10") {
                    continue;
                }
                if let Some(src) = extract_image_url(img, base_url) {
                    let lower = src.to_ascii_lowercase();
                    if (lower.contains("/wp-manga/")
                        || lower.contains("/series/")
                        || lower.contains("/chapters/")
                        || lower.contains("/chapter/"))
                        && !lower.contains("/theme/")
                        && !urls.contains(&src)
                    {
                        urls.push(src);
                    }
                }
            }
        }

        let pages = urls
            .into_iter()
            .enumerate()
            .map(|(i, image_url)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                Page {
                    index: i as u32,
                    image_url: image_url.replace(' ', "%20"),
                    headers,
                }
            })
            .collect();
        Ok(pages)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchResponse {
    #[serde(default)]
    posts: Vec<IkenPost>,
    #[serde(default)]
    total_count: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaDto {
    #[serde(default)]
    total_chapter_count: Option<usize>,
    post: IkenPost,
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    post: ChapterPost,
}

#[derive(Debug, Deserialize)]
struct ChapterPost {
    #[serde(default)]
    chapters: Vec<IkenChapter>,
}

#[derive(Debug, Deserialize)]
struct PageResponse {
    chapter: IkenPageData,
}

#[derive(Debug, Deserialize)]
struct IkenPageData {
    #[serde(default)]
    images: Vec<IkenImage>,
}

#[derive(Debug, Deserialize)]
struct IkenImage {
    url: String,
    #[serde(default)]
    order: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IkenGenre {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IkenPost {
    id: i64,
    slug: String,
    post_title: String,
    #[serde(default)]
    post_content: Option<String>,
    #[serde(default)]
    is_novel: bool,
    #[serde(default)]
    featured_image: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    series_type: Option<String>,
    #[serde(default)]
    series_status: Option<String>,
    #[serde(default)]
    genres: Vec<IkenGenre>,
    #[serde(default)]
    chapters: Vec<IkenChapter>,
}

impl IkenPost {
    fn is_novel(&self) -> bool {
        self.is_novel
            || self
                .series_type
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case("novel"))
    }

    fn into_work(self, base_url: &str) -> Work {
        let status = match self.series_status.as_deref() {
            Some("ONGOING" | "COMING_SOON" | "MASS_RELEASED") => WorkStatus::Ongoing,
            Some("COMPLETED") => WorkStatus::Completed,
            Some("CANCELLED" | "DROPPED") => WorkStatus::Cancelled,
            _ => WorkStatus::Unknown,
        };
        let description = self.post_content.map(|html| {
            let doc = Html::parse_fragment(&html);
            doc.root_element()
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        });
        let mut genres: Vec<String> = self.genres.into_iter().map(|g| g.name).collect();
        if let Some(st) = self.series_type
            && !st.is_empty()
        {
            genres.insert(0, st);
        }
        Work {
            url: format!("{base_url}/series/{}#{}", self.slug, self.id),
            title: self.post_title,
            thumbnail_url: self.featured_image,
            author: self.author.filter(|s| !s.is_empty()),
            artist: self.artist.filter(|s| !s.is_empty()),
            description: description.filter(|s| !s.is_empty()),
            genres,
            status,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IkenChapter {
    id: i64,
    slug: String,
    number: serde_json::Value,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    is_locked: Option<bool>,
    #[serde(default)]
    is_time_locked: Option<bool>,
    #[serde(default)]
    price: Option<i64>,
    #[serde(default)]
    chapter_purchased: Option<bool>,
}

impl IkenChapter {
    fn is_locked(&self) -> bool {
        self.is_locked.unwrap_or(false)
            || self.is_time_locked.unwrap_or(false)
            || (self.price.unwrap_or(0) != 0 && !self.chapter_purchased.unwrap_or(false))
    }

    fn into_chapter(self, base_url: &str, series_slug: &str) -> Chapter {
        let num_str = match &self.number {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            other => other.to_string(),
        };
        let chapter_number = num_str.parse::<f32>().ok();
        let name = match self.title.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(t) => format!("Chapter {num_str} - {t}"),
            None => format!("Chapter {num_str}"),
        };
        let locked = self.is_locked();
        let date_upload_ms = self.created_at.as_deref().and_then(parse_iso_date_ms);
        Chapter {
            url: format!("{base_url}/series/{series_slug}/{}#{}", self.slug, self.id),
            name,
            chapter_number,
            scanlator: None,
            date_text: self.created_at,
            date_upload_ms,
            locked,
        }
    }
}
