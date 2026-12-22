use manhwa_ext_sdk::html::{
    extract_image_url, parse_chapter_number, parse_iso_date_ms, resolve_url, select_el_attr,
    select_el_text, select_text, selector, text_of,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct ZeistMangaConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
    pub supports_latest: bool,
    pub chapter_category: String,
    pub popular_selector: String,
    pub details_selector: String,
    pub details_title_selector: String,
    pub details_desc_selector: String,
    pub details_genres_selector: String,
    pub details_thumb_selector: String,
    pub page_list_selector: String,
    /// Optional CSS selector + attribute name to read the chapter feed label (e.g. `[data-label]` + `data-label`).
    pub chapter_label_selector: Option<(String, String)>,
    /// Optional fallback selector for direct chapter links on the series page (used by Yokai).
    pub extra_chapter_link_selector: Option<String>,
}

impl ZeistMangaConfig {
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
            supports_latest: true,
            chapter_category: "Chapter".to_string(),
            popular_selector: "div.PopularPosts div.grid > figure, div.PopularPosts figure"
                .to_string(),
            details_selector: ".grid.gtc-235fr, main, body".to_string(),
            details_title_selector: "h1, #post-title".to_string(),
            details_desc_selector: "#synopsis, #syn_bod".to_string(),
            details_genres_selector: "div.mt-15 > a[rel=tag], a[rel=tag]".to_string(),
            details_thumb_selector: "img".to_string(),
            page_list_selector: "div.check-box div.separator, #reader div.separator, div.post-body"
                .to_string(),
            chapter_label_selector: None,
            extra_chapter_link_selector: None,
        }
    }
}

pub struct ZeistMangaSource {
    config: ZeistMangaConfig,
}

impl ZeistMangaSource {
    pub fn new(config: ZeistMangaConfig) -> Self {
        Self { config }
    }

    fn effective_base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn build_feed_query(&self, extra_query: &str) -> String {
        let mut q = format!(
            "{{label:\"Series\" label:\"Manga\" label:\"Manhwa\" label:\"Manhua\" label:\"Doujinshi\" }} -label:\"Anime\" -label:\"Novel\" -label:\"{}\"",
            self.config.chapter_category
        );
        if !extra_query.trim().is_empty() {
            q.push(' ');
            q.push_str(extra_query.trim());
        }
        q
    }

    fn fetch_feed_works(
        &self,
        client: &dyn HttpClient,
        page: u32,
        query: &str,
    ) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        let page = page.max(1);
        let max_results = 20u32;
        let start_index = max_results * (page - 1) + 1;
        let q = self.build_feed_query(query);
        let encoded_q: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let url = format!(
            "{base_url}/feeds/posts/default/?alt=json&orderby=published&max-results={}&start-index={start_index}&q={encoded_q}",
            max_results + 1
        );

        let resp = client.execute(
            HttpRequest::get(url)
                .header("Referer", format!("{base_url}/"))
                .header("Accept", "application/json"),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "ZeistManga feed returned HTTP {}",
                resp.status
            )));
        }
        let dto: ZeistFeedRoot = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("ZeistManga JSON error: {e}")))?;

        let entries = dto.feed.and_then(|f| f.entry).unwrap_or_default();
        let mut items: Vec<Work> = entries
            .into_iter()
            .filter_map(|e| e.into_work(&base_url))
            .collect();
        let has_next_page = items.len() > max_results as usize;
        if has_next_page {
            items.truncate(max_results as usize);
        }
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn extract_chapter_label(&self, doc: &Html, fallback_title: &str) -> String {
        if let Some((sel_str, attr)) = &self.config.chapter_label_selector
            && let Some(sel) = selector(sel_str)
            && let Some(el) = doc.select(&sel).next()
            && let Some(val) = el.value().attr(attr).map(str::trim).filter(|s| !s.is_empty())
        {
            return val.to_string();
        }

        // Standard ZeistManga script: clwd.run('LABEL') or label = 'LABEL'
        if let Some(sel) = selector("#clwd > script, #latest > script") {
            for script in doc.select(&sel) {
                let txt = script.inner_html();
                if let Some(label) = extract_between(&txt, "clwd.run('", "'")
                    .or_else(|| extract_between(&txt, "clwd.run(\"", "\""))
                    .or_else(|| extract_between(&txt, "label = '", "'"))
                    .or_else(|| extract_between(&txt, "label='", "'"))
                    && !label.trim().is_empty()
                    && label.trim() != "Series label"
                {
                    return label.trim().to_string();
                }
            }
        }
        fallback_title.to_string()
    }
}

fn extract_between<'a>(haystack: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let idx = haystack.find(start)? + start.len();
    let rest = &haystack[idx..];
    let end_idx = rest.find(end)?;
    Some(&rest[..end_idx])
}

impl Source for ZeistMangaSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("zeistmanga".to_string()),
            supports_latest: self.config.supports_latest,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        if !self.config.supports_latest {
            return self.fetch_feed_works(client, page, "");
        }
        let base_url = self.effective_base_url(client);
        let resp = client.execute(HttpRequest::get(&base_url))?;
        let doc = Html::parse_document(&resp.body);
        let mut items = Vec::new();
        if let Some(sel) = selector(&self.config.popular_selector) {
            let img_sel = selector("img");
            for fig in doc.select(&sel) {
                let link = select_el_attr(fig, "figcaption > a, a", "href");
                let title = select_el_text(fig, "figcaption > a, a");
                if let (Some(href), Some(title)) = (link, title) {
                    let url = resolve_url(&base_url, &href).unwrap_or(href);
                    let thumbnail_url = img_sel
                        .as_ref()
                        .and_then(|s| fig.select(s).next())
                        .and_then(|img| extract_image_url(img, &base_url));
                    items.push(Work {
                        url,
                        title,
                        thumbnail_url,
                        ..Default::default()
                    });
                }
            }
        }
        if items.is_empty() {
            return self.fetch_feed_works(client, page, "");
        }
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_feed_works(client, page, "")
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.fetch_feed_works(client, query.page, &query.query)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        let title = select_text(&doc, &self.config.details_title_selector)
            .unwrap_or_else(|| "Untitled".to_string());
        let description = select_text(&doc, &self.config.details_desc_selector);
        let genres = selector(&self.config.details_genres_selector)
            .map(|sel| {
                doc.select(&sel)
                    .map(text_of)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let thumbnail_url = selector(&self.config.details_selector)
            .and_then(|sel| doc.select(&sel).next())
            .and_then(|root| {
                selector(&self.config.details_thumb_selector)
                    .and_then(|s| root.select(&s).next())
            })
            .and_then(|img| extract_image_url(img, &base_url));

        Ok(Work {
            url: full_url,
            title,
            thumbnail_url,
            author: select_text(&doc, "span#author, #tauther"),
            artist: select_text(&doc, "span#artist"),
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
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        let fallback_title = select_text(&doc, &self.config.details_title_selector)
            .unwrap_or_default();
        let label = self.extract_chapter_label(&doc, &fallback_title);

        let mut chapters = Vec::new();
        if !label.is_empty() {
            let encoded_cat: String =
                url::form_urlencoded::byte_serialize(self.config.chapter_category.as_bytes())
                    .collect();
            let encoded_label: String =
                url::form_urlencoded::byte_serialize(label.as_bytes()).collect();
            let feed_url = format!(
                "{base_url}/feeds/posts/default/-/{encoded_cat}/{encoded_label}?alt=json&max-results=150&start-index=1"
            );
            if let Ok(feed_resp) = client.execute(
                HttpRequest::get(feed_url).header("Accept", "application/json"),
            ) && feed_resp.status < 400
                && let Ok(dto) = serde_json::from_str::<ZeistFeedRoot>(&feed_resp.body)
            {
                for entry in dto.feed.and_then(|f| f.entry).unwrap_or_default() {
                    if let Some(ch) = entry.into_chapter(&base_url) {
                        chapters.push(ch);
                    }
                }
            }
        }

        if let Some(extra_sel) = &self.config.extra_chapter_link_selector
            && let Some(sel) = selector(extra_sel)
        {
            for a in doc.select(&sel) {
                if let Some(href) = a.value().attr("href") {
                    let name = text_of(a);
                    let url = resolve_url(&base_url, href).unwrap_or_else(|| href.to_string());
                    if !chapters.iter().any(|c| c.url == url) {
                        chapters.push(Chapter {
                            url,
                            chapter_number: parse_chapter_number(&name),
                            name,
                            scanlator: None,
                            date_text: None,
                            date_upload_ms: None,
                            locked: false,
                        });
                    }
                }
            }
        }

        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        let container_sel = selector(&self.config.page_list_selector)
            .ok_or_else(|| ExtError::parse("invalid ZeistManga page selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;

        let mut pages = Vec::new();
        let mut idx = 0u32;
        for container in doc.select(&container_sel) {
            for img in container.select(&img_sel) {
                if let Some(image_url) = extract_image_url(img, &base_url)
                    && !pages.iter().any(|p: &Page| p.image_url == image_url)
                {
                    let mut headers = BTreeMap::new();
                    headers.insert("Referer".to_string(), format!("{base_url}/"));
                    pages.push(Page {
                        index: idx,
                        image_url,
                        headers,
                    });
                    idx += 1;
                }
            }
        }
        Ok(pages)
    }
}

#[derive(Debug, Deserialize)]
struct ZeistFeedRoot {
    feed: Option<ZeistFeed>,
}

#[derive(Debug, Deserialize)]
struct ZeistFeed {
    entry: Option<Vec<ZeistEntry>>,
}

#[derive(Debug, Deserialize)]
struct ZeistText {
    #[serde(rename = "$t")]
    t: String,
}

#[derive(Debug, Deserialize)]
struct ZeistLink {
    rel: String,
    href: String,
}

#[derive(Debug, Deserialize)]
struct ZeistThumb {
    url: String,
}

#[derive(Debug, Deserialize)]
struct ZeistEntry {
    title: Option<ZeistText>,
    published: Option<ZeistText>,
    updated: Option<ZeistText>,
    #[serde(default)]
    link: Vec<ZeistLink>,
    content: Option<ZeistText>,
    #[serde(rename = "media$thumbnail")]
    thumbnail: Option<ZeistThumb>,
}

impl ZeistEntry {
    fn alt_href(&self) -> Option<String> {
        self.link
            .iter()
            .find(|l| l.rel == "alternate")
            .map(|l| l.href.clone())
    }

    fn into_work(self, base_url: &str) -> Option<Work> {
        let title = self.title.as_ref()?.t.trim().to_string();
        let href = self.alt_href()?;
        let thumbnail_url = self
            .thumbnail
            .map(|t| t.url)
            .or_else(|| {
                let html = self.content.as_ref()?.t.as_str();
                let doc = Html::parse_fragment(html);
                selector("img")
                    .and_then(|s| doc.select(&s).next())
                    .and_then(|img| extract_image_url(img, base_url))
            });
        Some(Work {
            url: resolve_url(base_url, &href).unwrap_or(href),
            title,
            thumbnail_url,
            ..Default::default()
        })
    }

    fn into_chapter(self, base_url: &str) -> Option<Chapter> {
        let name = self.title.as_ref()?.t.trim().to_string();
        let href = self.alt_href()?;
        let date_text = self
            .published
            .or(self.updated)
            .map(|d| d.t.trim().to_string());
        let date_upload_ms = date_text.as_deref().and_then(parse_iso_date_ms);
        Some(Chapter {
            url: resolve_url(base_url, &href).unwrap_or(href),
            chapter_number: parse_chapter_number(&name),
            name,
            scanlator: None,
            date_text,
            date_upload_ms,
            locked: false,
        })
    }
}
