use manhwa_ext_sdk::html::{resolve_url, selector};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct ComicsGate;

impl ComicsGate {
    const BASE_URL: &'static str = "https://www.comicsgate.net";
    const POSTS_URL: &'static str = "https://www.comicsgate.net/home/wp-json/wp/v2/posts";

    pub fn new() -> Self {
        Self
    }

    fn reader_path(html: &str) -> Option<String> {
        let doc = Html::parse_fragment(html);
        let sel = selector("iframe[src*='/bonus/comics/']")?;
        let src = doc.select(&sel).next()?.value().attr("src")?;
        let full = resolve_url(Self::BASE_URL, src)?;
        let parsed = url::Url::parse(&full).ok()?;
        let path = parsed.path();
        let dir = path.rsplit_once('/')?.0;
        Some(format!("{dir}/"))
    }

    fn fetch_posts(&self, client: &dyn HttpClient, page: u32, query: &str) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let mut url = format!(
            "{}?categories=21&per_page=20&page={page}&_fields=link,title,content,date_gmt",
            Self::POSTS_URL
        );
        if !query.trim().is_empty() {
            let encoded: String =
                url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
            url.push_str(&format!("&search={encoded}"));
        }
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "ComicsGate API returned HTTP {}",
                resp.status
            )));
        }
        let total_pages = resp
            .headers
            .get("x-wp-totalpages")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1);
        let posts: Vec<WpPost> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("ComicsGate JSON error: {e}")))?;
        let items = posts
            .into_iter()
            .filter_map(|p| {
                let rpath = Self::reader_path(&p.content.rendered)?;
                let slug = p.link.trim_end_matches('/').rsplit('/').next()?.to_string();
                let title_doc = Html::parse_fragment(&p.title.rendered);
                let title = title_doc
                    .root_element()
                    .text()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim()
                    .to_string();
                Some(Work {
                    url: format!("{slug}#{rpath}"),
                    title,
                    thumbnail_url: Some(format!("{}{}l/1.jpg", Self::BASE_URL, rpath)),
                    status: WorkStatus::Completed,
                    ..Default::default()
                })
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: page < total_pages,
        })
    }
}

impl Source for ComicsGate {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.comicsgate".to_string(),
            name: "ComicsGate".to_string(),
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

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.fetch_posts(client, page, "")
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.fetch_posts(client, query.page, &query.query)
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let slug = work_url.split('#').next().unwrap_or(work_url);
        let url = format!(
            "{}?categories=21&slug={slug}&_fields=link,title,content,date_gmt",
            Self::POSTS_URL
        );
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        let posts: Vec<WpPost> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("ComicsGate details JSON error: {e}")))?;
        let post = posts
            .into_iter()
            .next()
            .ok_or_else(|| ExtError::parse("ComicsGate post not found"))?;
        let rpath = Self::reader_path(&post.content.rendered).unwrap_or_default();
        let title_doc = Html::parse_fragment(&post.title.rendered);
        let title = title_doc.root_element().text().collect::<Vec<_>>().join(" ").trim().to_string();
        Ok(Work {
            url: work_url.to_string(),
            title,
            thumbnail_url: if rpath.is_empty() {
                None
            } else {
                Some(format!("{}{}l/1.jpg", Self::BASE_URL, rpath))
            },
            status: WorkStatus::Completed,
            ..Default::default()
        })
    }

    fn chapter_list(
        &self,
        _client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let rpath = work_url
            .split_once('#')
            .map(|(_, p)| p.to_string())
            .ok_or_else(|| ExtError::parse("ComicsGate work_url missing reader path"))?;
        Ok(vec![Chapter {
            url: rpath,
            name: "العدد الكامل".to_string(),
            chapter_number: Some(1.0),
            scanlator: None,
            date_text: None,
            date_upload_ms: None,
            locked: false,
        }])
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let reader_url = format!("{}{}", Self::BASE_URL, chapter_url);
        let resp = client.execute(
            HttpRequest::get(format!("{reader_url}setting.xml"))
                .header("Referer", reader_url.clone()),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "ComicsGate setting.xml returned HTTP {}",
                resp.status
            )));
        }
        let clean_xml: String = resp.body.chars().filter(|&c| c != '\0').collect();
        let count: u32 = extract_xml_tag(&clean_xml, "pagecount")
            .or_else(|| extract_xml_tag(&clean_xml, "PageCount"))
            .and_then(|s| s.trim().parse().ok())
            .ok_or_else(|| ExtError::parse("ComicsGate pagecount missing"))?;
        Ok((1..=count)
            .map(|n| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), reader_url.clone());
                Page {
                    index: n - 1,
                    image_url: format!("{reader_url}m/{n}.jpg"),
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct WpPost {
    link: String,
    title: Rendered,
    content: Rendered,
}

#[derive(Debug, Deserialize)]
struct Rendered {
    rendered: String,
}

fn extract_xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    Some(&xml[start..start + end])
}

export_source!(ComicsGate::new);
