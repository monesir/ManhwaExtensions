use manhwa_ext_sdk::html::{
    extract_image_url, parse_chapter_number, parse_date_ms, resolve_url, select_el_attr,
    select_el_text, select_text, selector, text_of,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, FilterOption, FilterSpec, HttpClient, HttpRequest, Page, PagedWorks,
    SearchQuery, Source, SourceManifest, Work, WorkStatus,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Configuration for any MangaThemesia-based manhwa/manga site.
#[derive(Debug, Clone)]
pub struct MangaThemesiaConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
    pub manga_url_directory: String,
    pub listing_selector: String,
    pub listing_title_selector: String,
    pub details_title_selector: String,
    pub details_desc_selector: String,
    pub details_thumb_selector: String,
    pub details_genre_selector: String,
    pub chapter_selector: String,
    pub chapter_name_selector: String,
    pub chapter_date_selector: String,
    pub page_img_selector: String,
    /// Used by AreaManga (`action=get_secure_chapter_images`)
    pub use_secure_chapter_ajax: bool,
}

impl MangaThemesiaConfig {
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
            version_code: 1,
            version: "0.1.0".to_string(),
            nsfw: false,
            manga_url_directory: "manga".to_string(),
            listing_selector: "div.listupd div.bs div.bsx, div.listupd .manga-card-v".to_string(),
            listing_title_selector: "div.tt, .bigor .tt, h3 a".to_string(),
            details_title_selector: "h1.entry-title, .manga-title-large, .lh-title".to_string(),
            details_desc_selector:
                "div.entry-content[itemprop=description], div.synp, div.story-text, #manga-story"
                    .to_string(),
            details_thumb_selector: "div.thumb img, .manga-poster img, .lh-poster img".to_string(),
            details_genre_selector:
                "span.mgen a, div.wd-full span.mgen a, div.filter-tags a, .lh-genres a".to_string(),
            chapter_selector: "div#chapterlist ul li, #chapters-list-container .ch-item:not(.locked)"
                .to_string(),
            chapter_name_selector: "span.chapternum, .chap-num, .ch-num, a".to_string(),
            chapter_date_selector: "span.chapterdate, .chap-date, .ch-date".to_string(),
            page_img_selector: "#readerarea img, div.rdminimal img, .reading-content img".to_string(),
            use_secure_chapter_ajax: false,
        }
    }
}

pub struct MangaThemesiaSource {
    config: MangaThemesiaConfig,
}

impl MangaThemesiaSource {
    pub fn new(config: MangaThemesiaConfig) -> Self {
        Self { config }
    }

    fn effective_base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn parse_listing(&self, html: &str, base_url: &str) -> Result<PagedWorks, ExtError> {
        let doc = Html::parse_document(html);
        let item_sel = selector(&self.config.listing_selector)
            .ok_or_else(|| ExtError::parse("invalid MangaThemesia item selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;

        let mut items = Vec::new();
        for item in doc.select(&item_sel) {
            let link = select_el_attr(item, "a", "href");
            let title = select_el_text(item, &self.config.listing_title_selector)
                .or_else(|| select_el_attr(item, "a", "title"));
            if let (Some(href), Some(title)) = (link, title) {
                let url = resolve_url(base_url, &href).unwrap_or(href);
                let thumbnail_url = item
                    .select(&img_sel)
                    .next()
                    .and_then(|img| extract_image_url(img, base_url));
                items.push(Work {
                    url,
                    title,
                    thumbnail_url,
                    ..Default::default()
                });
            }
        }

        let has_next_page = selector("div.hpage a.r, a.next.page-numbers")
            .is_some_and(|sel| doc.select(&sel).next().is_some());

        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }
}

impl Source for MangaThemesiaSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("mangathemesia".to_string()),
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        let page = page.max(1);
        let url = format!(
            "{base_url}/{}/?page={page}&order=popular",
            self.config.manga_url_directory
        );
        let resp = client.execute(HttpRequest::get(url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaThemesia popular returned HTTP {}",
                resp.status
            )));
        }
        self.parse_listing(&resp.body, &base_url)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        let page = page.max(1);
        let url = format!(
            "{base_url}/{}/?page={page}&order=update",
            self.config.manga_url_directory
        );
        let resp = client.execute(HttpRequest::get(url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaThemesia latest returned HTTP {}",
                resp.status
            )));
        }
        self.parse_listing(&resp.body, &base_url)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        let page = query.page.max(1);
        let encoded: String = url::form_urlencoded::byte_serialize(query.query.as_bytes()).collect();
        let order = query
            .filters
            .get("order")
            .map(String::as_str)
            .filter(|o| matches!(*o, "update" | "popular" | "latest" | "title"));
        let status = query
            .filters
            .get("status")
            .map(String::as_str)
            .filter(|s| matches!(*s, "ongoing" | "completed" | "hiatus"));

        // If filters (order/status) are supplied, query the catalog directory directly
        if order.is_some() || status.is_some() {
            let mut params = Vec::new();
            if page > 1 {
                params.push(format!("page={page}"));
            }
            if !query.query.trim().is_empty() {
                params.push(format!("title={encoded}"));
            }
            if let Some(o) = order {
                params.push(format!("order={o}"));
            }
            if let Some(s) = status {
                params.push(format!("status={s}"));
            }
            let url = format!(
                "{base_url}/{}/?{}",
                self.config.manga_url_directory,
                params.join("&")
            );
            let resp =
                client.execute(HttpRequest::get(url).header("Referer", format!("{base_url}/")))?;
            if resp.status >= 400 {
                return Err(ExtError::network(format!(
                    "MangaThemesia filtered search returned HTTP {}",
                    resp.status
                )));
            }
            return self.parse_listing(&resp.body, &base_url);
        }

        let url = format!("{base_url}/page/{page}/?s={encoded}");
        let resp = client.execute(HttpRequest::get(url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaThemesia search returned HTTP {}",
                resp.status
            )));
        }
        let first = self.parse_listing(&resp.body, &base_url)?;
        if !first.items.is_empty() {
            return Ok(first);
        }
        // Fallback for MangaThemesia themes that search via `/{manga_url_directory}/?title=...` (e.g. LavaScans)
        let alt_url = if page > 1 {
            format!(
                "{base_url}/{}/?title={encoded}&page={page}",
                self.config.manga_url_directory
            )
        } else {
            format!(
                "{base_url}/{}/?title={encoded}",
                self.config.manga_url_directory
            )
        };
        if let Ok(alt_resp) =
            client.execute(HttpRequest::get(alt_url).header("Referer", format!("{base_url}/")))
            && alt_resp.status < 400
            && let Ok(alt) = self.parse_listing(&alt_resp.body, &base_url)
            && !alt.items.is_empty()
        {
            return Ok(alt);
        }
        Ok(first)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaThemesia details returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        let title = select_text(&doc, &self.config.details_title_selector)
            .unwrap_or_else(|| "Untitled".to_string());
        let description = select_text(&doc, &self.config.details_desc_selector);
        let genres = selector(&self.config.details_genre_selector)
            .map(|sel| {
                doc.select(&sel)
                    .map(text_of)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let thumbnail_url = selector(&self.config.details_thumb_selector)
            .and_then(|sel| doc.select(&sel).next())
            .and_then(|img| extract_image_url(img, &base_url));

        Ok(Work {
            url: full_url,
            title,
            thumbnail_url,
            author: None,
            artist: None,
            description,
            genres,
            status: WorkStatus::Unknown,
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaThemesia chapters returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        let ch_sel = selector(&self.config.chapter_selector)
            .ok_or_else(|| ExtError::parse("invalid MangaThemesia chapter selector"))?;

        let now_ms = client.now_ms();
        let mut chapters = Vec::new();
        for el in doc.select(&ch_sel) {
            let Some(href) = select_el_attr(el, "a", "href") else {
                continue;
            };
            let name = select_el_text(el, &self.config.chapter_name_selector)
                .unwrap_or_else(|| "Chapter".to_string());
            let date_text = select_el_text(el, &self.config.chapter_date_selector);
            let date_upload_ms = date_text
                .as_deref()
                .and_then(|d| parse_date_ms(d, now_ms));
            let url = resolve_url(&base_url, &href).unwrap_or(href);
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

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaThemesia pages returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        if self.config.use_secure_chapter_ajax
            && let Some(ch_id) = selector("#comment_post_ID")
                .and_then(|s| doc.select(&s).next())
                .and_then(|el| el.value().attr("value"))
                .filter(|v| !v.trim().is_empty())
        {
            let ajax_req = HttpRequest::post_form(
                format!("{base_url}/wp-admin/admin-ajax.php"),
                format!("action=get_secure_chapter_images&chapter_id={ch_id}"),
            )
            .header("Referer", full_url.clone())
            .header("X-Requested-With", "XMLHttpRequest");
            if let Ok(ajax_resp) = client.execute(ajax_req)
                && let Ok(parsed) = serde_json::from_str::<SecureChapterResponse>(&ajax_resp.body)
                && parsed.success
                && parsed.data.status == "unlocked"
                && let Some(content) = parsed.data.content
            {
                let inner = Html::parse_fragment(&content);
                if let Some(img_sel) = selector("img") {
                    let pages: Vec<Page> = inner
                        .select(&img_sel)
                        .filter_map(|img| extract_image_url(img, &base_url))
                        .enumerate()
                        .map(|(i, image_url)| {
                            let mut headers = BTreeMap::new();
                            headers.insert("Referer".to_string(), format!("{base_url}/"));
                            Page {
                                index: i as u32,
                                image_url,
                                headers,
                            }
                        })
                        .collect();
                    if !pages.is_empty() {
                        return Ok(pages);
                    }
                }
            }
        }

        // Standard MangaThemesia: try ts_reader.run JSON first, then #readerarea img
        if let Some(pages) = extract_ts_reader_pages(&resp.body, &base_url)
            && !pages.is_empty()
        {
            return Ok(pages);
        }

        let img_sel = selector(&self.config.page_img_selector)
            .ok_or_else(|| ExtError::parse("invalid MangaThemesia reader selector"))?;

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
        if pages.is_empty()
            && let Some(ns_sel) = selector("#readerarea noscript, noscript")
            && let Some(img_only) = selector("img")
        {
            for ns in doc.select(&ns_sel) {
                let raw_text: String = ns.text().collect();
                let candidate = if raw_text.contains("<img") {
                    raw_text
                } else {
                    ns.inner_html()
                };
                let frag = Html::parse_fragment(&candidate);
                for img in frag.select(&img_only) {
                    if let Some(image_url) = extract_image_url(img, &base_url) {
                        let mut headers = BTreeMap::new();
                        headers.insert("Referer".to_string(), format!("{base_url}/"));
                        pages.push(Page {
                            index: pages.len() as u32,
                            image_url,
                            headers,
                        });
                    }
                }
                if !pages.is_empty() {
                    break;
                }
            }
        }
        Ok(pages)
    }

    fn filter_list(&self) -> Vec<FilterSpec> {
        vec![
            FilterSpec::Sort {
                id: "order".to_string(),
                name: "Order by".to_string(),
                options: vec![
                    FilterOption { value: "update".to_string(), label: "Latest Update".to_string() },
                    FilterOption { value: "popular".to_string(), label: "Popular".to_string() },
                    FilterOption { value: "latest".to_string(), label: "Added".to_string() },
                    FilterOption { value: "title".to_string(), label: "A-Z".to_string() },
                ],
                default: "update".to_string(),
            },
            FilterSpec::Select {
                id: "status".to_string(),
                name: "Status".to_string(),
                options: vec![
                    FilterOption { value: "".to_string(), label: "All".to_string() },
                    FilterOption { value: "ongoing".to_string(), label: "Ongoing".to_string() },
                    FilterOption { value: "completed".to_string(), label: "Completed".to_string() },
                    FilterOption { value: "hiatus".to_string(), label: "Hiatus".to_string() },
                ],
                default: "".to_string(),
            },
        ]
    }
}

fn extract_ts_reader_pages(html: &str, base_url: &str) -> Option<Vec<Page>> {
    let marker = "ts_reader.run(";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find(");")?;
    let json_str = &rest[..end];
    let parsed: TsReaderData = serde_json::from_str(json_str).ok()?;
    let images = parsed.sources.into_iter().next()?.images;
    Some(
        images
            .into_iter()
            .enumerate()
            .map(|(i, url)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                Page {
                    index: i as u32,
                    image_url: url,
                    headers,
                }
            })
            .collect(),
    )
}

#[derive(Debug, Deserialize)]
struct TsReaderData {
    #[serde(default)]
    sources: Vec<TsReaderSource>,
}

#[derive(Debug, Deserialize)]
struct TsReaderSource {
    #[serde(default)]
    images: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct SecureChapterResponse {
    success: bool,
    data: SecureChapterData,
}

#[derive(Debug, Deserialize)]
struct SecureChapterData {
    status: String,
    #[serde(default)]
    content: Option<String>,
}
