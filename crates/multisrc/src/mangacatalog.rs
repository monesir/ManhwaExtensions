use manhwa_ext_sdk::html::{
    extract_image_url, parse_chapter_number, resolve_url, select_text, selector,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus,
};
use scraper::Html;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct MangaCatalogConfig {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub version_code: u32,
    pub version: String,
    pub nsfw: bool,
}

impl MangaCatalogConfig {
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
            version_code: 2,
            version: "0.1.0".to_string(),
            nsfw: false,
        }
    }
}

pub struct MangaCatalogSource {
    config: MangaCatalogConfig,
}

impl MangaCatalogSource {
    pub fn new(config: MangaCatalogConfig) -> Self {
        Self { config }
    }

    fn base_url(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("base_url")
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.config.base_url.clone())
    }

    fn source_name(&self, client: &dyn HttpClient) -> String {
        client
            .get_setting("name")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| self.config.name.clone())
    }
}

impl Source for MangaCatalogSource {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            lang: self.config.lang.clone(),
            base_url: self.config.base_url.clone(),
            version_code: self.config.version_code,
            version: self.config.version.clone(),
            nsfw: self.config.nsfw,
            template: Some("mangacatalog".to_string()),
            supports_latest: false,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let base_url = self.base_url(client);
        let name = self.source_name(client);
        Ok(PagedWorks {
            items: vec![Work {
                url: base_url,
                title: name,
                ..Default::default()
            }],
            has_next_page: false,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.popular(client, query.page)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let base_url = self.base_url(client);
        let full_url = resolve_url(&base_url, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaCatalog details returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let title = select_text(&doc, "div.container > h1, h1")
            .unwrap_or_else(|| self.source_name(client));
        let description = select_text(&doc, "div.bg-bg-secondary > div.px-6 > div.flex-col")
            .map(|s| s.split("Description").last().unwrap_or(&s).trim().to_string());
        let thumbnail_url = selector("div.flex > img, img")
            .and_then(|s| doc.select(&s).next())
            .and_then(|img| extract_image_url(img, &base_url));
        Ok(Work {
            url: full_url,
            title,
            thumbnail_url,
            author: None,
            artist: None,
            description,
            genres: Vec::new(),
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
                "MangaCatalog chapters returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let ch_sel = selector("a[href*='chapter'], div.bg-bg-secondary div.grid .col-span-4 > a")
            .ok_or_else(|| ExtError::parse("invalid MangaCatalog chapter selector"))?;

        let mut chapters = Vec::new();
        for a in doc.select(&ch_sel) {
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            let url = resolve_url(&base_url, href).unwrap_or_else(|| href.to_string());
            if !url.starts_with(&base_url) || chapters.iter().any(|c: &Chapter| c.url == url) {
                continue;
            }
            let name = a
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if name.is_empty() {
                continue;
            }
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
        Ok(chapters)
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let base_url = self.base_url(client);
        let full_url =
            resolve_url(&base_url, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaCatalog pages returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let img_sel = selector("img.js-page, img.pages__img")
            .ok_or_else(|| ExtError::parse("invalid MangaCatalog page selector"))?;
        let mut pages = Vec::new();
        for img in doc.select(&img_sel) {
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
        Ok(pages)
    }
}
