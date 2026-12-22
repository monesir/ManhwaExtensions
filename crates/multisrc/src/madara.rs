use manhwa_ext_sdk::html::{
    extract_image_url, parse_chapter_number, parse_date_ms, resolve_url, select_el_attr,
    select_el_text, select_text, selector, text_of,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, FilterOption, FilterSpec, HttpClient, HttpRequest, Page, PagedWorks,
    SearchQuery, Source, SourceManifest, Work, WorkStatus,
};
use scraper::Html;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MadaraChapterMode {
    /// POST `{work_url}/ajax/chapters/` (falls back to work page)
    MangaAjax,
    /// POST `{base_url}/wp-admin/admin-ajax.php` with `action=manga_get_chapters&manga={id}` (falls back to MangaAjax & page)
    AdminAjax,
    /// Chapters are directly inside the work page HTML
    MangaPage,
}

/// Configuration for any WordPress Madara-based manhwa/manga site.
#[derive(Debug, Clone)]
pub struct MadaraConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub mirrors: Vec<String>,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
    pub manga_sub_string: String,
    pub chapter_mode: MadaraChapterMode,
    pub archive_selector: String,
    pub archive_url_selector: String,
    pub details_title_selector: String,
    pub details_desc_selector: String,
    pub details_status_selector: String,
    pub details_thumb_selector: String,
    pub details_genre_selector: String,
    pub page_img_selector: String,
}

impl MadaraConfig {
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
            mirrors: Vec::new(),
            version_code: 1,
            version: "0.1.0".to_string(),
            nsfw: false,
            manga_sub_string: "manga".to_string(),
            chapter_mode: MadaraChapterMode::MangaAjax,
            archive_selector: "div.page-item-detail, div.c-tabs-item__content".to_string(),
            archive_url_selector: "div.post-title a, h3 a, h4 a".to_string(),
            details_title_selector: "div.post-title h1, div.post-title h3".to_string(),
            details_desc_selector:
                "div.description-summary div.summary__content, div.summary_content div.manga-excerpt"
                    .to_string(),
            details_status_selector:
                "div.post-status div.post-content_item:nth-child(2) div.summary-content, div.post-status div.summary-content"
                    .to_string(),
            details_thumb_selector: "div.summary_image img".to_string(),
            details_genre_selector: "div.genres-content a".to_string(),
            page_img_selector:
                "div.reading-content img.wp-manga-chapter-img, div.wp-manga-chapter-img img, div.page-break img, div.reading-content img"
                    .to_string(),
        }
    }
}

pub struct MadaraSource {
    config: MadaraConfig,
}

impl MadaraSource {
    pub fn new(config: MadaraConfig) -> Self {
        Self { config }
    }

    fn candidate_base_urls(&self, client: &dyn HttpClient) -> Vec<String> {
        if let Some(custom) = client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
        {
            return vec![custom.trim_end_matches('/').to_string()];
        }
        let mut urls = vec![self.config.base_url.clone()];
        for m in &self.config.mirrors {
            let clean = m.trim_end_matches('/').to_string();
            if !urls.contains(&clean) {
                urls.push(clean);
            }
        }
        urls
    }

    fn effective_base_url(&self, client: &dyn HttpClient) -> String {
        self.candidate_base_urls(client)
            .into_iter()
            .next()
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn fetch_with_mirrors(
        &self,
        client: &dyn HttpClient,
        path: &str,
    ) -> Result<(String, String), ExtError> {
        let mut last_err = ExtError::network("no base_url configured");
        for base in self.candidate_base_urls(client) {
            let url = format!("{base}{path}");
            match client.execute(HttpRequest::get(&url).header("Referer", format!("{base}/"))) {
                Ok(resp) if resp.status < 400 => return Ok((base, resp.body)),
                Ok(resp) => {
                    last_err = ExtError::network(format!("{url} returned HTTP {}", resp.status));
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    fn parse_listing(&self, html: &str, base_url: &str) -> Result<PagedWorks, ExtError> {
        let doc = Html::parse_document(html);
        let item_sel = selector(&self.config.archive_selector)
            .ok_or_else(|| ExtError::parse("invalid Madara item selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;

        let mut items = Vec::new();
        for item in doc.select(&item_sel) {
            let link = select_el_attr(item, &self.config.archive_url_selector, "href");
            let title = select_el_text(item, &self.config.archive_url_selector);
            if let (Some(href), Some(title)) = (link, title) {
                let url = resolve_url(base_url, &href).unwrap_or(href);
                let thumbnail_url = item.select(&img_sel).next().and_then(|img| {
                    img.value()
                        .attr("data-encrypted-src")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .and_then(|s| resolve_url(base_url, s))
                        .or_else(|| extract_image_url(img, base_url))
                });
                items.push(Work {
                    url,
                    title,
                    thumbnail_url,
                    ..Default::default()
                });
            }
        }

        let has_next_page = selector("a.nextpostslink, div.nav-previous a, a.next.page-numbers")
            .is_some_and(|sel| doc.select(&sel).next().is_some());

        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn parse_status(raw: &str) -> WorkStatus {
        let lower = raw.to_lowercase();
        if lower.contains("ongoing") || raw.contains("مستمر") {
            WorkStatus::Ongoing
        } else if lower.contains("completed") || raw.contains("مكتمل") {
            WorkStatus::Completed
        } else if lower.contains("hiatus") || raw.contains("متوقف") {
            WorkStatus::Hiatus
        } else if lower.contains("canceled") || lower.contains("cancelled") || raw.contains("ملغي")
        {
            WorkStatus::Cancelled
        } else {
            WorkStatus::Unknown
        }
    }

    fn parse_chapters_html(
        &self,
        html: &str,
        base_url: &str,
        now_ms: i64,
    ) -> Result<Vec<Chapter>, ExtError> {
        let doc = Html::parse_document(html);
        let ch_sel = selector("li.wp-manga-chapter")
            .ok_or_else(|| ExtError::parse("invalid Madara chapter selector"))?;

        let mut chapters = Vec::new();
        for el in doc.select(&ch_sel) {
            let Some(href) = select_el_attr(el, "a", "href") else {
                continue;
            };
            let trimmed_href = href.trim();
            if trimmed_href.is_empty()
                || trimmed_href == "#"
                || trimmed_href.starts_with("javascript:")
            {
                continue;
            }
            let name = select_el_text(el, "a").unwrap_or_else(|| "Chapter".to_string());
            let date_text = select_el_text(el, "span.chapter-release-date");
            let date_upload_ms = date_text
                .as_deref()
                .and_then(|d| parse_date_ms(d, now_ms));
            let url = resolve_url(base_url, &href).unwrap_or(href);
            chapters.push(Chapter {
                url,
                chapter_number: parse_chapter_number(&name),
                name,
                scanlator: None,
                date_text,
                date_upload_ms,
                locked: false,
            });
        }
        Ok(chapters)
    }
}

impl Source for MadaraSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("madara".to_string()),
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let path = if page == 1 {
            format!("/{}/?m_orderby=views", self.config.manga_sub_string)
        } else {
            format!(
                "/{}/page/{page}/?m_orderby=views",
                self.config.manga_sub_string
            )
        };
        let (base_url, body) = self.fetch_with_mirrors(client, &path)?;
        self.parse_listing(&body, &base_url)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let path = if page == 1 {
            format!("/{}/?m_orderby=latest", self.config.manga_sub_string)
        } else {
            format!(
                "/{}/page/{page}/?m_orderby=latest",
                self.config.manga_sub_string
            )
        };
        let (base_url, body) = self.fetch_with_mirrors(client, &path)?;
        self.parse_listing(&body, &base_url)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let page = query.page.max(1);
        let encoded: String = url::form_urlencoded::byte_serialize(query.query.as_bytes()).collect();
        let mut path = if page == 1 {
            format!("/?s={encoded}&post_type=wp-manga")
        } else {
            format!("/page/{page}/?s={encoded}&post_type=wp-manga")
        };
        if let Some(sort) = query.filters.get("sort").map(String::as_str)
            && matches!(sort, "latest" | "views" | "trending" | "rating" | "new-manga")
        {
            path.push_str(&format!("&m_orderby={sort}"));
        }
        if let Some(status) = query.filters.get("status").map(String::as_str)
            && matches!(status, "on-going" | "end" | "on-hold" | "canceled")
        {
            path.push_str(&format!("&status[]={status}"));
        }
        let (base_url, body) = self.fetch_with_mirrors(client, &path)?;
        self.parse_listing(&body, &base_url)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Madara work details returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        let title = select_text(&doc, &self.config.details_title_selector)
            .unwrap_or_else(|| "Untitled".to_string());
        let description = select_text(&doc, &self.config.details_desc_selector);
        let author = select_text(&doc, "div.author-content a");
        let artist = select_text(&doc, "div.artist-content a");
        let status = select_text(&doc, &self.config.details_status_selector)
            .map(|s| Self::parse_status(&s))
            .unwrap_or(WorkStatus::Unknown);

        let genres = selector(&self.config.details_genre_selector)
            .map(|sel| {
                doc.select(&sel)
                    .map(text_of)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let thumbnail_url = selector(&self.config.details_thumb_selector)
            .and_then(|sel| doc.select(&sel).next())
            .and_then(|img| extract_image_url(img, &base_url));

        Ok(Work {
            url: full_url,
            title,
            thumbnail_url,
            author,
            artist,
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
        let base_url = self.effective_base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let trimmed = full_url.trim_end_matches('/');
        let now_ms = client.now_ms();

        if self.config.chapter_mode == MadaraChapterMode::MangaAjax {
            let ajax_url = format!("{trimmed}/ajax/chapters/");
            let req = HttpRequest::post_form(ajax_url, "")
                .header("Referer", format!("{trimmed}/"))
                .header("X-Requested-With", "XMLHttpRequest");
            if let Ok(resp) = client.execute(req)
                && resp.status < 400
            {
                let chapters = self.parse_chapters_html(&resp.body, &base_url, now_ms)?;
                if !chapters.is_empty() {
                    return Ok(chapters);
                }
            }
        }

        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Madara chapters returned HTTP {}",
                resp.status
            )));
        }

        if self.config.chapter_mode == MadaraChapterMode::AdminAjax {
            let doc = Html::parse_document(&resp.body);
            if let Some(manga_id) = selector("#manga-chapters-holder")
                .and_then(|s| doc.select(&s).next())
                .and_then(|el| el.value().attr("data-id"))
            {
                let req = HttpRequest::post_form(
                    format!("{base_url}/wp-admin/admin-ajax.php"),
                    format!("action=manga_get_chapters&manga={manga_id}"),
                )
                .header("Referer", format!("{trimmed}/"))
                .header("X-Requested-With", "XMLHttpRequest");
                if let Ok(ajax_resp) = client.execute(req)
                    && ajax_resp.status < 400
                {
                    let chapters = self.parse_chapters_html(&ajax_resp.body, &base_url, now_ms)?;
                    if !chapters.is_empty() {
                        return Ok(chapters);
                    }
                }
            }
        }

        let chapters = self.parse_chapters_html(&resp.body, &base_url, now_ms)?;
        if !chapters.is_empty() {
            return Ok(chapters);
        }

        // Last resort: try MangaAjax if page had none
        let ajax_url = format!("{trimmed}/ajax/chapters/");
        let req = HttpRequest::post_form(ajax_url, "")
            .header("Referer", format!("{trimmed}/"))
            .header("X-Requested-With", "XMLHttpRequest");
        if let Ok(ajax_resp) = client.execute(req)
            && ajax_resp.status < 400
        {
            return self.parse_chapters_html(&ajax_resp.body, &base_url, now_ms);
        }

        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Madara page list returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        let img_sel = selector(&self.config.page_img_selector)
            .ok_or_else(|| ExtError::parse("invalid Madara page selector"))?;

        let mut pages = Vec::new();
        for (idx, img) in doc.select(&img_sel).enumerate() {
            if let Some(image_url) = extract_image_url(img, &base_url) {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                pages.push(Page {
                    index: idx as u32,
                    image_url,
                    headers,
                });
            }
        }
        Ok(pages)
    }

    fn filter_list(&self) -> Vec<FilterSpec> {
        vec![
            FilterSpec::Sort {
                id: "sort".to_string(),
                name: "Sort by".to_string(),
                options: vec![
                    FilterOption { value: "latest".to_string(), label: "Latest".to_string() },
                    FilterOption { value: "views".to_string(), label: "Popular".to_string() },
                    FilterOption { value: "trending".to_string(), label: "Trending".to_string() },
                    FilterOption { value: "rating".to_string(), label: "Rating".to_string() },
                    FilterOption { value: "new-manga".to_string(), label: "New".to_string() },
                ],
                default: "latest".to_string(),
            },
            FilterSpec::Select {
                id: "status".to_string(),
                name: "Status".to_string(),
                options: vec![
                    FilterOption { value: "".to_string(), label: "All".to_string() },
                    FilterOption { value: "on-going".to_string(), label: "Ongoing".to_string() },
                    FilterOption { value: "end".to_string(), label: "Completed".to_string() },
                    FilterOption { value: "on-hold".to_string(), label: "On Hold".to_string() },
                    FilterOption { value: "canceled".to_string(), label: "Canceled".to_string() },
                ],
                default: "".to_string(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manhwa_ext_sdk::HttpResponse;

    struct MockClient {
        body: String,
    }

    impl HttpClient for MockClient {
        fn execute(&self, request: HttpRequest) -> Result<HttpResponse, ExtError> {
            Ok(HttpResponse {
                status: 200,
                url: request.url,
                headers: BTreeMap::new(),
                body: self.body.clone(),
            })
        }
    }

    #[test]
    fn parses_madara_listing_and_pages() {
        let source = MadaraSource::new(MadaraConfig::new(
            "ar.demo",
            "Demo Madara",
            "ar",
            "https://demo.example",
        ));

        let listing_html = r#"
            <div class="page-item-detail">
                <img data-src="/covers/solo.jpg" />
                <div class="post-title"><a href="/manga/solo-leveling/">Solo Leveling</a></div>
            </div>
            <a class="nextpostslink" href="/manga/page/2/">Next</a>
        "#;
        let works = source
            .popular(&MockClient { body: listing_html.into() }, 1)
            .unwrap();
        assert_eq!(works.items.len(), 1);
        assert_eq!(works.items[0].title, "Solo Leveling");
        assert!(works.has_next_page);
    }
}
