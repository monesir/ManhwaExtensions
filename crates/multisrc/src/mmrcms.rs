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
pub struct MmrCmsConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
    pub item_path: String,
    pub listing_selector: String,
    pub details_title_selector: String,
}

impl MmrCmsConfig {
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
            item_path: "manga".to_string(),
            listing_selector: "div.media, div.chapter-container".to_string(),
            details_title_selector: ".listmanga-header, .widget-title, .panel-heading".to_string(),
        }
    }
}

pub struct MmrCmsSource {
    config: MmrCmsConfig,
}

impl MmrCmsSource {
    pub fn new(config: MmrCmsConfig) -> Self {
        Self { config }
    }

    fn effective_base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn parse_listing(
        &self,
        html: &str,
        base_url: &str,
        item_selector: &str,
    ) -> Result<PagedWorks, ExtError> {
        let doc = Html::parse_document(html);
        let sel = selector(item_selector)
            .ok_or_else(|| ExtError::parse("invalid MMRCMS listing selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("invalid img selector"))?;

        let mut items = Vec::new();
        for el in doc.select(&sel) {
            let link = select_el_attr(el, ".media-heading a, .manga-heading a, h5 a", "href")
                .or_else(|| select_el_attr(el, "a", "href"));
            let title = select_el_text(el, ".media-heading a, .manga-heading a, h5 a")
                .or_else(|| select_el_attr(el, "a", "title"))
                .or_else(|| select_el_text(el, "a"));
            if let (Some(href), Some(title)) = (link, title) {
                let url = resolve_url(base_url, &href).unwrap_or(href);
                if items.iter().any(|w: &Work| w.url == url) {
                    continue;
                }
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
        let has_next_page = selector(".pagination a[rel=next]")
            .is_some_and(|s| doc.select(&s).next().is_some());
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }
}

impl Source for MmrCmsSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("mmrcms".to_string()),
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        let page = page.max(1);
        let url = format!("{base_url}/filterList?page={page}&sortBy=views&asc=false");
        let resp = client.execute(HttpRequest::get(url))?;
        self.parse_listing(&resp.body, &base_url, &self.config.listing_selector)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        let page = page.max(1);
        let url = format!("{base_url}/latest-release?page={page}");
        let resp = client.execute(HttpRequest::get(url))?;
        self.parse_listing(&resp.body, &base_url, "div.mangalist div.manga-item")
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let base_url = self.effective_base_url(client);
        if query.query.trim().is_empty() {
            return self.popular(client, query.page);
        }
        let encoded: String =
            url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
        let url = format!("{base_url}/search?query={encoded}");
        let resp = client.execute(
            HttpRequest::get(url).header("Accept", "application/json"),
        )?;
        let dto: SearchResultDto = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MMRCMS search JSON error: {e}")))?;
        let items = dto
            .suggestions
            .into_iter()
            .map(|s| {
                let work_url = format!("{base_url}/{}/{}", self.config.item_path, s.data);
                let thumb = format!(
                    "{base_url}/uploads/manga/{}/cover/cover_250x350.jpg",
                    s.data
                );
                Work {
                    url: work_url,
                    title: s.value,
                    thumbnail_url: Some(thumb),
                    ..Default::default()
                }
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        let title = select_text(&doc, &self.config.details_title_selector)
            .unwrap_or_else(|| "Untitled".to_string());
        let description = select_text(&doc, ".row .well p, .row .well");
        let thumbnail_url = selector(".row img.img-responsive, .boxed img")
            .and_then(|s| doc.select(&s).next())
            .and_then(|img| extract_image_url(img, &base_url));
        let genres = selector(".panel-body a[href*='/category/'], dd a")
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
        let base_url = self.effective_base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        let ch_sel = selector("ul.chapters > li:not(.btn), table.table tr")
            .ok_or_else(|| ExtError::parse("invalid MMRCMS chapter selector"))?;

        let mut chapters = Vec::new();
        for el in doc.select(&ch_sel) {
            let Some(href) = select_el_attr(el, "h5 a, a", "href") else {
                continue;
            };
            let name = select_el_text(el, "h5 a, a").unwrap_or_else(|| "Chapter".to_string());
            let date_text = select_el_text(el, ".date-chapter-title-rtl, .date");
            let url = resolve_url(&base_url, &href).unwrap_or(href);
            chapters.push(Chapter {
                url,
                chapter_number: parse_chapter_number(&name),
                name,
                scanlator: None,
                date_text,
                date_upload_ms: None,
                locked: false,
            });
        }
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.effective_base_url(client);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        let img_sel = selector("div#all > img.img-responsive, div#all img")
            .ok_or_else(|| ExtError::parse("invalid MMRCMS page selector"))?;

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
}

#[derive(Debug, Deserialize)]
struct SearchResultDto {
    #[serde(default)]
    suggestions: Vec<SuggestionDto>,
}

#[derive(Debug, Deserialize)]
struct SuggestionDto {
    value: String,
    data: String,
}
