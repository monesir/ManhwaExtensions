use manhwa_ext_sdk::html::{
    extract_image_url, parse_chapter_number, resolve_url, select_el_attr, select_el_text,
    select_text, selector, text_of,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct MangaTik;

impl MangaTik {
    const BASE_URL: &'static str = "https://mangatik.com";

    pub fn new() -> Self {
        Self
    }

    fn parse_cards(&self, html: &str) -> Result<PagedWorks, ExtError> {
        let doc = Html::parse_document(html);
        let card_sel = selector("article.manga-card")
            .ok_or_else(|| ExtError::parse("invalid MangaTik card selector"))?;
        let img_sel = selector("img.manga-poster, img").ok_or_else(|| ExtError::parse("img"))?;

        let mut items = Vec::new();
        for card in doc.select(&card_sel) {
            let link = select_el_attr(card, ".manga-title > a, a", "href");
            let title = select_el_text(card, ".manga-title > a, .manga-title");
            if let (Some(href), Some(title)) = (link, title) {
                let url = resolve_url(Self::BASE_URL, &href).unwrap_or(href);
                let thumbnail_url = card
                    .select(&img_sel)
                    .next()
                    .and_then(|img| extract_image_url(img, Self::BASE_URL));
                items.push(Work {
                    url,
                    title,
                    thumbnail_url,
                    ..Default::default()
                });
            }
        }
        let has_next_page = selector("a.btn").is_some_and(|sel| {
            doc.select(&sel).any(|el| {
                text_of(el).contains("التالي")
                    && el
                        .value()
                        .attr("href")
                        .is_some_and(|h| h.starts_with("?page="))
            })
        });
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }
}

impl Source for MangaTik {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangatik".to_string(),
            name: "MangaTik".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 2,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let url = format!("{}/manga?sort=views&page={}", Self::BASE_URL, page.max(1));
        let resp = client.execute(HttpRequest::get(url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTik popular returned HTTP {}",
                resp.status
            )));
        }
        self.parse_cards(&resp.body)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let url = format!("{}/latest?page={}", Self::BASE_URL, page.max(1));
        let resp = client.execute(HttpRequest::get(url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTik latest returned HTTP {}",
                resp.status
            )));
        }
        self.parse_cards(&resp.body)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let encoded: String =
            url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
        let url = format!(
            "{}/manga?q={encoded}&page={}",
            Self::BASE_URL,
            query.page.max(1)
        );
        let resp = client.execute(HttpRequest::get(url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTik search returned HTTP {}",
                resp.status
            )));
        }
        self.parse_cards(&resp.body)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let full_url =
            resolve_url(Self::BASE_URL, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        if let Some(sel) = selector("script[type='application/ld+json']")
            && let Some(script) = doc.select(&sel).next()
            && let Ok(ld) = serde_json::from_str::<MangaJsonLd>(&script.inner_html())
        {
            let mut status = WorkStatus::Unknown;
            if let Some(bsel) = selector("span.badge") {
                for b in doc.select(&bsel) {
                    let t = text_of(b);
                    if t.contains("مستمر") {
                        status = WorkStatus::Ongoing;
                    } else if t.contains("مكتمل") {
                        status = WorkStatus::Completed;
                    } else if t.contains("متوقف") {
                        status = WorkStatus::Hiatus;
                    }
                }
            }
            return Ok(Work {
                url: full_url,
                title: ld.name,
                thumbnail_url: ld.image.and_then(|i| i.url),
                author: ld.author.and_then(|a| a.name),
                artist: None,
                description: ld.description,
                genres: ld.genre.unwrap_or_default(),
                status,
            });
        }

        Ok(Work {
            url: full_url,
            title: select_text(&doc, "h1").unwrap_or_else(|| "Untitled".to_string()),
            ..Default::default()
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let full_url =
            resolve_url(Self::BASE_URL, work_url).unwrap_or_else(|| work_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);
        let ch_sel = selector("a.chapter-item-card")
            .ok_or_else(|| ExtError::parse("invalid MangaTik chapter selector"))?;

        let mut chapters = Vec::new();
        for a in doc.select(&ch_sel) {
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            let ch_num = a.value().attr("data-chapter").unwrap_or("");
            let name = select_el_text(a, "span")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("الفصل {ch_num}"));
            let url = resolve_url(Self::BASE_URL, href).unwrap_or_else(|| href.to_string());
            chapters.push(Chapter {
                url,
                chapter_number: ch_num.parse::<f32>().ok().or_else(|| parse_chapter_number(&name)),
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
        let full_url =
            resolve_url(Self::BASE_URL, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);
        let img_sel = selector("img.webtoon-image")
            .ok_or_else(|| ExtError::parse("invalid MangaTik page selector"))?;

        Ok(doc
            .select(&img_sel)
            .filter_map(|img| extract_image_url(img, Self::BASE_URL))
            .enumerate()
            .map(|(i, image_url)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url,
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct MangaJsonLd {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    image: Option<ImageObj>,
    #[serde(default)]
    genre: Option<Vec<String>>,
    #[serde(default)]
    author: Option<AuthorObj>,
}

#[derive(Debug, Deserialize)]
struct ImageObj {
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AuthorObj {
    name: Option<String>,
}

export_source!(MangaTik::new);
