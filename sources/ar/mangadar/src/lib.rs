use manhwa_ext_sdk::html::{
    extract_image_url, resolve_url, select_el_text, select_text, selector, text_of,
};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub struct MangaDar;

impl MangaDar {
    const BASE_URL: &'static str = "https://mangadar.com";

    pub fn new() -> Self {
        Self
    }

    fn parse_list_page(&self, html: &str) -> Result<PagedWorks, ExtError> {
        let doc = Html::parse_document(html);
        let a_sel = selector("a[href*='/manga/']")
            .ok_or_else(|| ExtError::parse("invalid MangaDar selector"))?;
        let img_sel = selector("img").ok_or_else(|| ExtError::parse("img"))?;

        let mut items = Vec::new();
        for a in doc.select(&a_sel) {
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            let full = resolve_url(Self::BASE_URL, href).unwrap_or_else(|| href.to_string());
            let Ok(parsed) = url::Url::parse(&full) else {
                continue;
            };
            let segs: Vec<&str> = parsed
                .path_segments()
                .map(|s| s.filter(|p| !p.is_empty()).collect())
                .unwrap_or_default();
            if segs.len() != 2 || segs[0] != "manga" || segs[1] == "page" {
                continue;
            }
            let slug = segs[1].to_string();
            if items.iter().any(|w: &Work| w.url == slug) {
                continue;
            }
            let title = a
                .select(&img_sel)
                .next()
                .and_then(|img| img.value().attr("alt").map(str::trim))
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .or_else(|| select_el_text(a, "h3, h4, .font-semibold"))
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let thumbnail_url = a
                .select(&img_sel)
                .next()
                .and_then(|img| extract_image_url(img, Self::BASE_URL));
            items.push(Work {
                url: slug,
                title,
                thumbnail_url,
                ..Default::default()
            });
        }
        let has_next_page = selector("a.next, a[rel=next]")
            .is_some_and(|s| doc.select(&s).next().is_some());
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn find_matching_bracket(s: &str, start: usize) -> Option<usize> {
        let bytes = s.as_bytes();
        let mut depth = 0i32;
        for (i, &b) in bytes.iter().enumerate().skip(start) {
            if b == b'[' {
                depth += 1;
            } else if b == b']' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }
}

impl Source for MangaDar {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangadar".to_string(),
            name: "MangaDar".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 3,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: true,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let url = if page == 1 {
            format!("{}/manga/", Self::BASE_URL)
        } else {
            format!("{}/manga/page/{page}/", Self::BASE_URL)
        };
        let resp = client.execute(HttpRequest::get(url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaDar popular returned HTTP {}",
                resp.status
            )));
        }
        self.parse_list_page(&resp.body)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let page = page.max(1);
        let url = if page == 1 {
            format!("{}/manga/?sort=new", Self::BASE_URL)
        } else {
            format!("{}/manga/page/{page}/?sort=new", Self::BASE_URL)
        };
        let resp = client.execute(HttpRequest::get(url))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaDar latest returned HTTP {}",
                resp.status
            )));
        }
        self.parse_list_page(&resp.body)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        if query.query.trim().is_empty() {
            return self.popular(client, query.page);
        }
        let encoded: String =
            url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
        let url = format!(
            "{}/wp-admin/admin-ajax.php?action=mangaverse_search&q={encoded}",
            Self::BASE_URL
        );
        let resp = client.execute(HttpRequest::get(url).header("Accept", "application/json"))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaDar search returned HTTP {}",
                resp.status
            )));
        }
        let dto: SearchResponse = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaDar search JSON error: {e}")))?;
        let items = dto
            .data
            .into_iter()
            .filter_map(|item| {
                let slug = item
                    .url
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()?
                    .to_string();
                Some(Work {
                    url: slug,
                    title: item.title,
                    thumbnail_url: Some(item.cover),
                    ..Default::default()
                })
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let full_url = if work_url.starts_with("http") {
            work_url.to_string()
        } else {
            format!("{}/manga/{}/", Self::BASE_URL, work_url.trim_matches('/'))
        };
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);

        let title = select_text(&doc, "h1").unwrap_or_else(|| "Untitled".to_string());
        let description = selector("meta[name=description]")
            .and_then(|s| doc.select(&s).next())
            .and_then(|m| m.value().attr("content").map(str::to_string))
            .filter(|s| !s.trim().is_empty())
            .or_else(|| select_text(&doc, "p.text-neutral-400"));
        let thumbnail_url = selector("meta[property='og:image']")
            .and_then(|s| doc.select(&s).next())
            .and_then(|m| m.value().attr("content").map(str::to_string));
        let genres = selector("a[href*='/genre/']")
            .map(|s| {
                let mut g = Vec::new();
                for el in doc.select(&s) {
                    let t = text_of(el);
                    if !t.is_empty() && !g.contains(&t) {
                        g.push(t);
                    }
                }
                g
            })
            .unwrap_or_default();

        let status = if resp.body.contains("مستمر") {
            WorkStatus::Ongoing
        } else if resp.body.contains("مكتمل") {
            WorkStatus::Completed
        } else {
            WorkStatus::Unknown
        };

        Ok(Work {
            url: work_url.to_string(),
            title,
            thumbnail_url,
            author: None,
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
        let full_url = if work_url.starts_with("http") {
            work_url.to_string()
        } else {
            format!("{}/manga/{}/", Self::BASE_URL, work_url.trim_matches('/'))
        };
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);
        let sel = selector("div[x-data]").ok_or_else(|| ExtError::parse("x-data sel"))?;

        for el in doc.select(&sel) {
            let Some(xdata) = el.value().attr("x-data") else {
                continue;
            };
            let Some(rows_pos) = xdata.find("rows:") else {
                continue;
            };
            let Some(rel_start) = xdata[rows_pos..].find('[') else {
                continue;
            };
            let start = rows_pos + rel_start;
            let Some(end) = Self::find_matching_bracket(xdata, start) else {
                continue;
            };
            let rows_json = &xdata[start..=end];
            if let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(rows_json) {
                let mut chapters = Vec::new();
                for row in rows {
                    let Some(arr) = row.as_array() else {
                        continue;
                    };
                    if arr.len() < 4 {
                        continue;
                    }
                    let num_str = match &arr[1] {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        _ => continue,
                    };
                    let Some(ch_url) = arr[2].as_str().filter(|s| !s.trim().is_empty()) else {
                        continue;
                    };
                    let ts = arr[3]
                        .as_i64()
                        .or_else(|| arr[3].as_str().and_then(|s| s.parse::<i64>().ok()))
                        .map(|s| s * 1000);
                    chapters.push(Chapter {
                        url: resolve_url(Self::BASE_URL, ch_url)
                            .unwrap_or_else(|| ch_url.to_string()),
                        name: format!("الفصل {num_str}"),
                        chapter_number: num_str.parse::<f32>().ok(),
                        scanlator: None,
                        date_text: None,
                        date_upload_ms: ts,
                        locked: false,
                    });
                }
                return Ok(chapters);
            }
        }
        Ok(Vec::new())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let full_url =
            resolve_url(Self::BASE_URL, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let resp = client.execute(HttpRequest::get(&full_url))?;
        let doc = Html::parse_document(&resp.body);
        let sel = selector(".reader-page img, .reading-content img")
            .ok_or_else(|| ExtError::parse("invalid MangaDar page selector"))?;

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
struct SearchResponse {
    #[serde(default)]
    data: Vec<SearchItem>,
}

#[derive(Debug, Deserialize)]
struct SearchItem {
    title: String,
    url: String,
    cover: String,
}

export_source!(MangaDar::new);
