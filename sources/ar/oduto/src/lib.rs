use manhwa_ext_sdk::html::{extract_image_url, parse_chapter_number, resolve_url, selector};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct Oduto;

impl Oduto {
    const BASE_URL: &'static str = "https://nb19u.blogspot.com";

    pub fn new() -> Self {
        Self
    }

    fn boruto_work() -> Work {
        Work {
            url: "مانجا بوروتو".to_string(),
            title: "BORUTO: Two Blue Vortex".to_string(),
            thumbnail_url: Some("https://blogger.googleusercontent.com/img/b/R29vZ2xl/AVvXsEggWB9vWPMqjEvIoDsJSO29OmW-srULDQD3cS9HJ8cDk0vq2jLwDerUX-i61CqmZf62eBVmWZwU5CgXi0p2lxhKrh2_nZum3p-k3q9QJ2uozove0QAbOKtbd1QPjytjrJc9UsL65X4BbFdgcicLDYubD9LgY1Kco8wyhDGm4YEOim8u1TL42gOFe16NaaEP/s3464/4D55C3C5-9168-4103-B45C-99B52B58B6A5.jpeg".to_string()),
            author: Some("Masashi Kishimoto".to_string()),
            artist: Some("Mikio Ikemoto".to_string()),
            description: None,
            genres: vec!["شونين".into(), "دراما".into(), "خيال".into(), "أكشن".into(), "نينجا".into()],
            status: WorkStatus::Ongoing,
        }
    }
}

impl Source for Oduto {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.oduto".to_string(),
            name: "Oduto".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 2,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: false,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, _client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        Ok(PagedWorks {
            items: vec![Self::boruto_work()],
            has_next_page: false,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.popular(client, query.page)
    }

    fn work_details(&self, _client: &dyn HttpClient, _work_url: &str) -> Result<Work, ExtError> {
        Ok(Self::boruto_work())
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let encoded: String = url::form_urlencoded::byte_serialize(work_url.as_bytes()).collect();
        let url = format!(
            "{}/feeds/posts/summary/-/{encoded}?alt=json&max-results=500",
            Self::BASE_URL
        );
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Oduto feed returned HTTP {}",
                resp.status
            )));
        }
        let dto: BloggerRoot = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("Oduto JSON error: {e}")))?;
        Ok(dto
            .feed
            .entry
            .into_iter()
            .filter_map(|e| {
                let href = e.link.into_iter().find(|l| l.rel == "alternate")?.href;
                let name = e.title.t.trim().to_string();
                Some(Chapter {
                    url: resolve_url(Self::BASE_URL, &href).unwrap_or(href),
                    chapter_number: parse_chapter_number(&name),
                    name,
                    scanlator: e.author.into_iter().next().map(|a| a.name.t),
                    date_text: Some(e.published.t),
                    date_upload_ms: None,
                    locked: false,
                })
            })
            .collect())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let full_url =
            resolve_url(Self::BASE_URL, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);
        let sel = selector("div#post-body img, .post-body img")
            .ok_or_else(|| ExtError::parse("invalid Oduto selector"))?;
        Ok(doc
            .select(&sel)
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
struct BloggerRoot {
    feed: BloggerFeed,
}

#[derive(Debug, Deserialize)]
struct BloggerFeed {
    #[serde(default)]
    entry: Vec<BloggerEntry>,
}

#[derive(Debug, Deserialize)]
struct BloggerEntry {
    title: TextField,
    published: TextField,
    #[serde(default)]
    link: Vec<BloggerLink>,
    #[serde(default)]
    author: Vec<BloggerAuthor>,
}

#[derive(Debug, Deserialize)]
struct BloggerLink {
    rel: String,
    href: String,
}

#[derive(Debug, Deserialize)]
struct BloggerAuthor {
    name: TextField,
}

#[derive(Debug, Deserialize)]
struct TextField {
    #[serde(rename = "$t")]
    t: String,
}

export_source!(Oduto::new);
