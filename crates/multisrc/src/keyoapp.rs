use manhwa_ext_sdk::html::{
    extract_image_url, parse_chapter_number, resolve_url, select_el_attr, select_el_text,
    select_text, selector, text_of,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct KeyoappConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
}

impl KeyoappConfig {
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
            version_code: 31,
            version: "0.1.0".to_string(),
            nsfw: false,
        }
    }
}

pub struct KeyoappSource {
    config: KeyoappConfig,
}

impl KeyoappSource {
    pub fn new(config: KeyoappConfig) -> Self {
        Self { config }
    }

    fn base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn extract_bg_url(el: scraper::ElementRef<'_>, base_url: &str) -> Option<String> {
        if let Some(sel) = selector("[style*='background-image'], [style*='photoURL']")
            && let Some(node) = el.select(&sel).next()
            && let Some(style) = node.value().attr("style")
            && let Some(start) = style.find("url(")
        {
            let rest = &style[start + 4..];
            if let Some(end) = rest.find(')') {
                let raw = rest[..end].trim().trim_matches(|c| c == '\'' || c == '"');
                if !raw.is_empty() {
                    return resolve_url(base_url, raw);
                }
            }
        }
        selector("img")
            .and_then(|s| el.select(&s).next())
            .and_then(|img| extract_image_url(img, base_url))
    }

    fn parse_cards(&self, doc: &Html, base_url: &str, css: &str) -> Vec<Work> {
        let Some(sel) = selector(css) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for el in doc.select(&sel) {
            let link = select_el_attr(el, "a[href]", "href")
                .or_else(|| el.value().attr("href").map(str::to_string));
            let title = select_el_attr(el, "a[href]", "title")
                .or_else(|| el.value().attr("title").map(str::to_string))
                .or_else(|| select_el_text(el, "h3, h2, .truncate, a[href]"));
            if let (Some(href), Some(title)) = (link, title) {
                let url = resolve_url(base_url, &href).unwrap_or(href);
                if items.iter().any(|w: &Work| w.url == url) {
                    continue;
                }
                let thumbnail_url = Self::extract_bg_url(el, base_url);
                items.push(Work {
                    url,
                    title,
                    thumbnail_url,
                    ..Default::default()
                });
            }
        }
        items
    }

    fn extract_cdn_url(html: &str) -> Option<String> {
        for needle in ["cdn.keyoapp.com", "cdn1.keyoapp.com", "cdn2.keyoapp.com", ".keyoapp.com"] {
            if let Some(pos) = html.find(needle) {
                let start = html[..pos]
                    .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-')
                    .map(|i| i + 1)
                    .unwrap_or(0);
                let host = &html[start..pos + needle.len()];
                if !host.is_empty() {
                    return Some(format!("https://{host}/uploads"));
                }
            }
        }
        None
    }
}

impl Source for KeyoappSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("keyoapp".to_string()),
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let resp = client.execute(HttpRequest::get(&base_url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Keyoapp popular returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let items = self.parse_cards(
            &doc,
            &base_url,
            "div.group.overflow-hidden.grid, div.grid > div.group, a.series-card, .series-grid a[href]",
        );
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn latest(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let resp = client.execute(HttpRequest::get(format!("{base_url}/latest/")))?;
        if resp.status >= 400 {
            return self.popular(client, 1);
        }
        let doc = Html::parse_document(&resp.body);
        let items = self.parse_cards(
            &doc,
            &base_url,
            "div.grid > div.group, div.group.overflow-hidden.grid, a.series-card",
        );
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let q = query.query.trim().to_lowercase();
        let encoded: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let url = if q.is_empty() {
            format!("{base_url}/series")
        } else {
            format!("{base_url}/series?q={encoded}")
        };
        let resp = match client.execute(HttpRequest::get(&url)) {
            Ok(r) if r.status < 400 => r,
            _ => {
                let v2_url = if q.is_empty() {
                    format!("{base_url}/?browse=1")
                } else {
                    format!("{base_url}/?browse=1&q={encoded}")
                };
                client.execute(HttpRequest::get(v2_url))?
            }
        };
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Keyoapp search returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let mut items = self.parse_cards(
            &doc,
            &base_url,
            "#searched_series_page > button, div.grid > div.group, a.series-card",
        );
        if !q.is_empty() {
            items.retain(|w| w.title.to_lowercase().contains(&q));
        }
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Keyoapp details returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let title =
            select_text(&doc, "div.grid > h1, h1").unwrap_or_else(|| "Untitled".to_string());
        let description = select_text(&doc, "#expand_content p, #series-desc");
        let thumbnail_url = selector("meta[property='og:image']")
            .and_then(|s| doc.select(&s).next())
            .and_then(|m| m.value().attr("content").map(str::to_string));
        let genres = selector("a[href*='genre='], a[href*='?browse&tag']")
            .map(|sel| {
                doc.select(&sel)
                    .map(text_of)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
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
        let base_url = self.base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Keyoapp chapters returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        // Keyoapp V2 check: [data-series-uid][data-series-slug] -> /?_chapters_html=1&series_slug=...
        if let Some(slug) = selector("[data-series-uid][data-series-slug]")
            .and_then(|s| doc.select(&s).next())
            .and_then(|el| el.value().attr("data-series-slug"))
            .filter(|s| !s.is_empty())
        {
            let api_url = format!("{base_url}/?_chapters_html=1&series_slug={slug}");
            if let Ok(ch_resp) = client.execute(
                HttpRequest::get(api_url)
                    .header("Accept", "application/json")
                    .header("Referer", full_url.clone()),
            ) && ch_resp.status < 400
                && let Ok(dto) = serde_json::from_str::<ChaptersV2Dto>(&ch_resp.body)
            {
                let rows_doc = Html::parse_fragment(&dto.rows_html);
                if let Some(row_sel) = selector("a.chapter-row[href]") {
                    let chapters: Vec<Chapter> = rows_doc
                        .select(&row_sel)
                        .filter(|el| el.value().attr("data-ch-locked") != Some("1"))
                        .filter_map(|el| {
                            let href = el.value().attr("href")?;
                            let name = el
                                .value()
                                .attr("data-ch-label")
                                .map(str::to_string)
                                .unwrap_or_else(|| text_of(el));
                            let url = resolve_url(&base_url, href).unwrap_or_else(|| href.to_string());
                            let date_upload_ms = el
                                .value()
                                .attr("data-ch-date")
                                .and_then(|d| d.parse::<i64>().ok())
                                .map(|s| s * 1000);
                            Some(Chapter {
                                url,
                                chapter_number: parse_chapter_number(&name),
                                name,
                                scanlator: None,
                                date_text: None,
                                date_upload_ms,
                                locked: false,
                            })
                        })
                        .collect();
                    if !chapters.is_empty() {
                        return Ok(chapters);
                    }
                }
            }
        }

        // Keyoapp V1: #chapters > a, #chapters > div
        let ch_sel = selector("#chapters > a, #chapters > div")
            .ok_or_else(|| ExtError::parse("invalid Keyoapp chapter selector"))?;
        let coin_sel = selector("img[alt*='Coin']");
        let mut chapters = Vec::new();
        for el in doc.select(&ch_sel) {
            let txt = text_of(el);
            if txt.contains("Upcoming")
                || coin_sel
                    .as_ref()
                    .is_some_and(|s| el.select(s).next().is_some())
            {
                continue;
            }
            let Some(href) = el
                .value()
                .attr("href")
                .map(str::to_string)
                .or_else(|| select_el_attr(el, "a[href]", "href"))
            else {
                continue;
            };
            let name = select_el_text(el, ".text-sm").unwrap_or_else(|| txt.clone());
            let url = resolve_url(&base_url, &href).unwrap_or(href);
            chapters.push(Chapter {
                url,
                chapter_number: parse_chapter_number(&name),
                name,
                scanlator: None,
                date_text: select_el_text(el, ".text-xs"),
                date_upload_ms: None,
                locked: false,
            });
        }
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.base_url(client);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Keyoapp pages returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        // V2: #strip-reader img.reader-page
        if let Some(v2_sel) = selector("#strip-reader img.reader-page") {
            let v2_pages: Vec<Page> = doc
                .select(&v2_sel)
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
            if !v2_pages.is_empty() {
                return Ok(v2_pages);
            }
        }

        // V1: #pages > img with uid attribute + cdn_url, or src
        let cdn_url = Self::extract_cdn_url(&resp.body);
        let img_sel = selector("#pages > img, #pages img")
            .ok_or_else(|| ExtError::parse("invalid Keyoapp page selector"))?;
        let mut pages = Vec::new();
        for img in doc.select(&img_sel) {
            let url = if let (Some(uid), Some(cdn)) = (
                img.value().attr("uid").filter(|s| !s.is_empty()),
                cdn_url.as_deref(),
            ) {
                Some(format!("{cdn}/{uid}"))
            } else {
                extract_image_url(img, &base_url)
            };
            if let Some(image_url) = url {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{base_url}/"));
                pages.push(Page {
                    index: pages.len() as u32,
                    image_url,
                    headers,
                });
            }
        }
        if pages.is_empty() {
            // Fallback for newer Keyoapp/RitharScans-style readers embedding /chapters/ image URLs
            if let Some(ch_img_sel) = selector("img[src*='/chapters/'], img[data-src*='/chapters/']") {
                for img in doc.select(&ch_img_sel) {
                    if let Some(image_url) = extract_image_url(img, &base_url)
                        && !pages.iter().any(|p: &Page| p.image_url == image_url)
                    {
                        let mut headers = BTreeMap::new();
                        headers.insert("Referer".to_string(), format!("{base_url}/"));
                        pages.push(Page {
                            index: pages.len() as u32,
                            image_url,
                            headers,
                        });
                    }
                }
            }
        }
        if pages.is_empty() {
            // Last resort: extract /chapters/...(webp|jpg|jpeg|png) URLs from inline JSON/scripts
            for part in resp.body.split("https://").skip(1) {
                let end = part
                    .find(|c: char| matches!(c, '"' | '\'' | '\\' | '<' | '>' | ' ' | ')' | '}'))
                    .unwrap_or(part.len());
                let candidate = format!("https://{}", &part[..end]);
                if candidate.contains("/chapters/")
                    && (candidate.ends_with(".webp")
                        || candidate.ends_with(".jpg")
                        || candidate.ends_with(".jpeg")
                        || candidate.ends_with(".png"))
                    && !pages.iter().any(|p: &Page| p.image_url == candidate)
                {
                    let mut headers = BTreeMap::new();
                    headers.insert("Referer".to_string(), format!("{base_url}/"));
                    pages.push(Page {
                        index: pages.len() as u32,
                        image_url: candidate,
                        headers,
                    });
                }
            }
        }
        Ok(pages)
    }
}

#[derive(Debug, Deserialize)]
struct ChaptersV2Dto {
    #[serde(default)]
    rows_html: String,
}
