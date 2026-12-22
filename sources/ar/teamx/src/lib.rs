use manhwa_ext_sdk::html::{
    extract_image_url, parse_chapter_number, resolve_url, select_el_attr, select_el_text,
    select_text, selector, text_of,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use std::collections::BTreeMap;

pub struct TeamX;

impl TeamX {
    const DEFAULT_BASE_URL: &'static str = "https://fareeqx.com";

    pub fn new() -> Self {
        Self
    }

    fn base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| Self::DEFAULT_BASE_URL.to_string())
    }

    fn parse_series_grid(&self, html: &str, base_url: &str) -> Result<PagedWorks, ExtError> {
        let doc = Html::parse_document(html);
        let item_sel = selector("div.listupd div.bsx")
            .ok_or_else(|| ExtError::parse("invalid TeamX grid selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;

        let mut items = Vec::new();
        for el in doc.select(&item_sel) {
            let link = select_el_attr(el, "a", "href");
            let title = select_el_attr(el, "a", "title").or_else(|| select_el_text(el, "div.tt, h3"));
            if let (Some(href), Some(title)) = (link, title) {
                let url = resolve_url(base_url, &href).unwrap_or(href);
                let thumbnail_url = el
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
        let has_next_page =
            selector("a[rel=next]").is_some_and(|s| doc.select(&s).next().is_some());
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn parse_chapter_cards(&self, doc: &Html, base_url: &str, show_locked: bool) -> Vec<Chapter> {
        let Some(card_sel) = selector("div.chapter-card") else {
            return Vec::new();
        };
        let locked_sel = selector("span.locked");

        let mut chapters = Vec::new();
        for el in doc.select(&card_sel) {
            let is_locked = locked_sel
                .as_ref()
                .is_some_and(|s| el.select(s).next().is_some());
            if is_locked && !show_locked {
                continue;
            }
            let Some(href) = select_el_attr(el, "a", "href") else {
                continue;
            };
            let ch_num = el.value().attr("data-number").unwrap_or("").trim();
            let ch_title = select_el_text(el, "div.chapter-info div.chapter-title");
            let name = match ch_title {
                Some(ref t)
                    if !t.is_empty()
                        && t != ch_num
                        && t != &format!("الفصل {ch_num}")
                        && t != &format!("الفصل رقم {ch_num}") =>
                {
                    format!("الفصل {ch_num} - {t}")
                }
                _ if !ch_num.is_empty() => format!("الفصل {ch_num}"),
                _ => select_el_text(el, "a").unwrap_or_else(|| "الفصل".to_string()),
            };
            let date_upload_ms = el
                .value()
                .attr("data-date")
                .and_then(|v| v.parse::<i64>().ok())
                .map(|secs| secs * 1000);
            let url = resolve_url(base_url, &href).unwrap_or(href);
            chapters.push(Chapter {
                url,
                chapter_number: ch_num.parse::<f32>().ok().or_else(|| parse_chapter_number(&name)),
                name,
                scanlator: None,
                date_text: None,
                date_upload_ms,
                locked: is_locked,
            });
        }
        chapters
    }
}

impl Source for TeamX {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.teamx".to_string(),
            name: "Team X".to_string(),
            lang: "ar".to_string(),
            base_url: Self::DEFAULT_BASE_URL.to_string(),
            version_code: 37,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let url = if page > 1 {
            format!("{base_url}/series/?page={page}")
        } else {
            format!("{base_url}/series/")
        };
        let resp = client.execute(HttpRequest::get(url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "TeamX popular returned HTTP {}",
                resp.status
            )));
        }
        self.parse_series_grid(&resp.body, &base_url)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let url = if page > 1 {
            format!("{base_url}/?page={page}")
        } else {
            base_url.clone()
        };
        let resp = client.execute(HttpRequest::get(url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "TeamX latest returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let box_sel = selector("div.last-chapter div.box")
            .ok_or_else(|| ExtError::parse("invalid TeamX latest selector"))?;
        let img_sel = selector("div.imgu img, img").ok_or_else(|| ExtError::parse("img sel"))?;

        let mut items = Vec::new();
        for el in doc.select(&box_sel) {
            let link = select_el_attr(el, "div.info a", "href");
            let title = select_el_text(el, "div.info a h3, div.info a");
            if let (Some(href), Some(title)) = (link, title) {
                let url = resolve_url(&base_url, &href).unwrap_or(href);
                let thumbnail_url = el
                    .select(&img_sel)
                    .next()
                    .and_then(|img| extract_image_url(img, &base_url))
                    .map(|u| u.replace("thumbnail_", ""));
                items.push(Work {
                    url,
                    title,
                    thumbnail_url,
                    ..Default::default()
                });
            }
        }
        let has_next_page =
            selector("a[rel=next]").is_some_and(|s| doc.select(&s).next().is_some());
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        if query.query.trim().is_empty() {
            return self.popular(client, query.page);
        }
        let encoded: String =
            url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
        let url = if query.page > 1 {
            format!("{base_url}/search?keyword={encoded}&page={}", query.page)
        } else {
            format!("{base_url}/search?keyword={encoded}")
        };
        let resp = client.execute(HttpRequest::get(url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "TeamX search returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let card_sel = selector("div.tx-grid a.tx-card")
            .ok_or_else(|| ExtError::parse("invalid TeamX search selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("img sel"))?;

        let mut items = Vec::new();
        for card in doc.select(&card_sel) {
            let Some(href) = card.value().attr("href") else {
                continue;
            };
            let title = select_el_text(card, "h3").unwrap_or_else(|| text_of(card));
            let url = resolve_url(&base_url, href).unwrap_or_else(|| href.to_string());
            let thumbnail_url = card
                .select(&img_sel)
                .next()
                .and_then(|img| extract_image_url(img, &base_url))
                .map(|u| u.replace("thumbnail_", ""));
            items.push(Work {
                url,
                title,
                thumbnail_url,
                ..Default::default()
            });
        }
        let has_next_page = selector(".tx-pager > a.tx-pager-btn:last-child")
            .is_some_and(|s| doc.select(&s).next().is_some());
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "TeamX details returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);

        let title =
            select_text(&doc, "div.author-info-title h1").unwrap_or_else(|| "Untitled".to_string());
        let description = select_text(&doc, "div.review-content p, div.review-content");
        let genres = selector("div.review-author-info a")
            .map(|sel| {
                doc.select(&sel)
                    .map(text_of)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let thumbnail_url = selector("div.text-right img")
            .and_then(|sel| doc.select(&sel).next())
            .and_then(|img| extract_image_url(img, &base_url));

        let mut status = WorkStatus::Unknown;
        let mut author = None;
        if let Some(info_sel) = selector(".full-list-info") {
            for info in doc.select(&info_sel) {
                let txt = text_of(info);
                if txt.contains("الحالة") {
                    if txt.contains("مستمر") || txt.contains("قادم") {
                        status = WorkStatus::Ongoing;
                    } else if txt.contains("مكتمل") {
                        status = WorkStatus::Completed;
                    } else if txt.contains("متوقف") {
                        status = WorkStatus::Hiatus;
                    }
                } else if txt.contains("الرسام") {
                    if let Some(val) = select_el_text(info, "small:nth-child(2)")
                        && val != "غير معروف"
                    {
                        author = Some(val);
                    }
                }
            }
        }

        Ok(Work {
            url: full_url,
            title,
            thumbnail_url,
            author,
            artist: None,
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
        let base_url = self.base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "TeamX chapters returned HTTP {}",
                resp.status
            )));
        }
        let show_locked = client
            .get_setting("show_locked_chapters")
            .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
        let doc = Html::parse_document(&resp.body);
        let mut chapters = self.parse_chapter_cards(&doc, &base_url, show_locked);

        let last_page = selector("ul.pagination a.page-link")
            .map(|sel| {
                doc.select(&sel)
                    .filter_map(|a| text_of(a).parse::<u32>().ok())
                    .max()
                    .unwrap_or(1)
            })
            .unwrap_or(1)
            .min(10); // safety cap per single call

        for page in 2..=last_page {
            let page_url = format!("{full_url}?page={page}");
            if let Ok(p_resp) = client
                .execute(HttpRequest::get(page_url).header("Referer", format!("{base_url}/")))
                && p_resp.status < 400
            {
                let p_doc = Html::parse_document(&p_resp.body);
                chapters.extend(self.parse_chapter_cards(&p_doc, &base_url, show_locked));
            }
        }

        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.base_url(client);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp =
            client.execute(HttpRequest::get(&full_url).header("Referer", format!("{base_url}/")))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "TeamX pages returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let sel = selector("div.image_list canvas[data-src], div.image_list img[src], div.image_list img[data-src]")
            .ok_or_else(|| ExtError::parse("invalid TeamX page selector"))?;

        let mut pages = Vec::new();
        for (idx, el) in doc.select(&sel).enumerate() {
            if let Some(image_url) = extract_image_url(el, &base_url) {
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
}

export_source!(TeamX::new);
