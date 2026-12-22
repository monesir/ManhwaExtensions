use manhwa_ext_sdk::html::selector;
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct FlameComics;

impl FlameComics {
    const BASE_URL: &'static str = "https://flamecomics.xyz";
    const CDN_URL: &'static str = "https://cdn.flamecomics.xyz/uploads/images/series";

    pub fn new() -> Self {
        Self
    }

    fn fetch_build_id(&self, client: &dyn HttpClient) -> Result<String, ExtError> {
        let resp = client.execute(HttpRequest::get(Self::BASE_URL))?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "FlameComics home returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let sel = selector("script#__NEXT_DATA__")
            .ok_or_else(|| ExtError::parse("invalid __NEXT_DATA__ selector"))?;
        let raw = doc
            .select(&sel)
            .next()
            .map(|el| el.inner_html())
            .ok_or_else(|| ExtError::parse("FlameComics __NEXT_DATA__ missing"))?;
        let dto: BuildIdDto = serde_json::from_str(&raw)
            .map_err(|e| ExtError::parse(format!("FlameComics buildId JSON error: {e}")))?;
        Ok(dto.build_id)
    }

    fn fetch_next_json<T: for<'de> Deserialize<'de>>(
        &self,
        client: &dyn HttpClient,
        path: &str,
    ) -> Result<T, ExtError> {
        let build_id = self.fetch_build_id(client)?;
        let url = format!("{}/_next/data/{build_id}/{path}", Self::BASE_URL);
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("Referer", format!("{}/", Self::BASE_URL)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "FlameComics data returned HTTP {}",
                resp.status
            )));
        }
        let dto: NextDataDto<T> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("FlameComics JSON error: {e}")))?;
        Ok(dto.page_props)
    }
}

impl Source for FlameComics {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "en.flamecomics".to_string(),
            name: "Flame Comics".to_string(),
            lang: "en".to_string(),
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

    fn popular(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let mut dto: BrowseDto = self.fetch_next_json(client, "browse.json")?;
        dto.series
            .sort_by_key(|s| s.popularity_rank.unwrap_or(i64::MAX));
        let items = dto
            .series
            .into_iter()
            .filter_map(SeriesDto::into_work)
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn latest(&self, client: &dyn HttpClient, _page: u32) -> Result<PagedWorks, ExtError> {
        let dto: LatestDto = self.fetch_next_json(client, "latest.json")?;
        let items = dto
            .all_series
            .into_iter()
            .filter_map(SeriesDto::into_work)
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let dto: BrowseDto = self.fetch_next_json(client, "browse.json")?;
        let q = query.query.trim().to_lowercase();
        let items = dto
            .series
            .into_iter()
            .filter(|s| q.is_empty() || s.title.to_lowercase().contains(&q))
            .filter_map(SeriesDto::into_work)
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: false,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let id = work_url.trim_matches('/').rsplit('/').next().unwrap_or(work_url);
        let dto: SeriesPageDto =
            self.fetch_next_json(client, &format!("series/{id}.json?id={id}"))?;
        dto.series
            .into_work()
            .ok_or_else(|| ExtError::parse("FlameComics series missing id"))
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let id = work_url.trim_matches('/').rsplit('/').next().unwrap_or(work_url);
        let dto: SeriesPageDto =
            self.fetch_next_json(client, &format!("series/{id}.json?id={id}"))?;
        Ok(dto
            .chapters
            .into_iter()
            .map(|c| {
                let num_str = match &c.chapter {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Number(n) => n.to_string(),
                    other => other.to_string(),
                };
                let num = num_str.parse::<f32>().ok();
                let name = match c.title.as_deref().filter(|t| !t.trim().is_empty()) {
                    Some(t) => format!("Chapter {num_str} - {t}"),
                    None => format!("Chapter {num_str}"),
                };
                Chapter {
                    url: format!("/series/{}/{}", c.series_id, c.token),
                    name,
                    chapter_number: num,
                    scanlator: None,
                    date_text: None,
                    date_upload_ms: Some(c.release_date * 1000),
                    locked: false,
                }
            })
            .collect())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let parts: Vec<&str> = chapter_url
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        let (series_id, token) = if parts.len() >= 3 && parts[0] == "series" {
            (parts[1], parts[2])
        } else if parts.len() >= 2 {
            (parts[parts.len() - 2], parts[parts.len() - 1])
        } else {
            return Err(ExtError::parse("FlameComics invalid chapter_url"));
        };
        let dto: ChapterPageDto = self.fetch_next_json(
            client,
            &format!("series/{series_id}/{token}.json?id={series_id}&token={token}"),
        )?;
        let ch = dto.chapter;
        Ok(ch
            .images
            .into_values()
            .enumerate()
            .map(|(i, img)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url: format!(
                        "{}/{}/{}/{}?{}",
                        Self::CDN_URL,
                        ch.series_id,
                        ch.token,
                        img.name,
                        ch.release_date
                    ),
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildIdDto {
    build_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NextDataDto<T> {
    page_props: T,
}

#[derive(Debug, Deserialize)]
struct BrowseDto {
    #[serde(default)]
    series: Vec<SeriesDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestDto {
    #[serde(default)]
    all_series: Vec<SeriesDto>,
}

#[derive(Debug, Deserialize)]
struct SeriesPageDto {
    series: SeriesDto,
    #[serde(default)]
    chapters: Vec<ChapterDto>,
}

#[derive(Debug, Deserialize)]
struct ChapterPageDto {
    chapter: ChapterImagesDto,
}

#[derive(Debug, Deserialize)]
struct SeriesDto {
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    cover: Option<String>,
    #[serde(default)]
    r#type: Option<String>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    author: Option<Vec<String>>,
    #[serde(default)]
    artist: Option<Vec<String>>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    series_id: Option<i64>,
    #[serde(default)]
    last_edit: i64,
    #[serde(rename = "popularityRank", default)]
    popularity_rank: Option<i64>,
}

impl SeriesDto {
    fn into_work(self) -> Option<Work> {
        let id = self.series_id?;
        let thumbnail_url = self
            .cover
            .map(|c| format!("{}/{id}/{c}?{}", FlameComics::CDN_URL, self.last_edit));
        let description = self.description.map(|html| {
            let frag = Html::parse_fragment(&html);
            frag.root_element()
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        });
        let status = match self.status.as_deref().map(|s| s.to_lowercase()).as_deref() {
            Some("ongoing") => WorkStatus::Ongoing,
            Some("completed") => WorkStatus::Completed,
            Some("hiatus") => WorkStatus::Hiatus,
            Some("dropped") => WorkStatus::Cancelled,
            _ => WorkStatus::Unknown,
        };
        let mut genres = self.tags.unwrap_or_default();
        if let Some(t) = self.r#type {
            genres.insert(0, t);
        }
        Some(Work {
            url: format!("/series/{id}"),
            title: self.title,
            thumbnail_url,
            author: self.author.map(|v| v.join(", ")).filter(|s| !s.is_empty()),
            artist: self.artist.map(|v| v.join(", ")).filter(|s| !s.is_empty()),
            description,
            genres,
            status,
        })
    }
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    chapter: serde_json::Value,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    release_date: i64,
    series_id: i64,
    token: String,
}

#[derive(Debug, Deserialize)]
struct ChapterImagesDto {
    #[serde(default)]
    release_date: i64,
    series_id: i64,
    token: String,
    #[serde(default)]
    images: BTreeMap<String, ImageDto>,
}

#[derive(Debug, Deserialize)]
struct ImageDto {
    name: String,
}

export_source!(FlameComics::new);
