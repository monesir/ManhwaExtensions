use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub struct MangaTime;

impl MangaTime {
    const BASE_URL: &'static str = "https://mangatime.org";
    const LIMIT: u32 = 24;

    pub fn new() -> Self {
        Self
    }

    fn to_image(url: &str) -> String {
        let t = url.replace(' ', "%20");
        if t.starts_with("http") {
            t
        } else {
            format!("{}{t}", Self::BASE_URL)
        }
    }

    fn trpc_query<I: Serialize, O: for<'de> Deserialize<'de>>(
        &self,
        client: &dyn HttpClient,
        endpoint: &str,
        input: &I,
    ) -> Result<O, ExtError> {
        let envelope = serde_json::json!({ "0": { "json": input } });
        let input_str = serde_json::to_string(&envelope)
            .map_err(|e| ExtError::parse(format!("tRPC encode error: {e}")))?;
        let encoded: String = url::form_urlencoded::byte_serialize(input_str.as_bytes()).collect();
        let url = format!("{}/api/trpc/{endpoint}?batch=1&input={encoded}", Self::BASE_URL);
        let resp = client.execute(
            HttpRequest::get(url)
                .header("Accept", "application/json")
                .header("Referer", format!("{}/", Self::BASE_URL)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "MangaTime tRPC returned HTTP {}",
                resp.status
            )));
        }
        let mut list: Vec<TrpcResponse<O>> = serde_json::from_str(&resp.body)
            .map_err(|e| ExtError::parse(format!("MangaTime tRPC JSON error: {e}")))?;
        list.pop()
            .map(|r| r.result.data.json)
            .ok_or_else(|| ExtError::parse("empty tRPC batch response"))
    }

    fn search_series(
        &self,
        client: &dyn HttpClient,
        page: u32,
        sort_by: &str,
        query: Option<&str>,
    ) -> Result<PagedWorks, ExtError> {
        let input = SearchDto {
            page: page.max(1),
            limit: Self::LIMIT,
            sort_by: sort_by.to_string(),
            sort_order: "desc".to_string(),
            query: query.map(str::to_string).filter(|s| !s.trim().is_empty()),
        };
        let dto: MangaListDto = self.trpc_query(client, "search.searchSeries", &input)?;
        let items = dto
            .results
            .into_iter()
            .map(|m| Work {
                url: format!("/{}/{}#{}", m.r#type, m.slug, m.id),
                title: m.title,
                thumbnail_url: Some(Self::to_image(&m.cover_url)),
                ..Default::default()
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page: dto.has_more,
        })
    }
}

impl Source for MangaTime {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.mangatime".to_string(),
            name: "MangaTime".to_string(),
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
        self.search_series(client, page, "popularity", None)
    }

    fn latest(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        self.search_series(client, page, "recent", None)
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        self.search_series(client, query.page, "popularity", Some(&query.query))
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let path_part = work_url.split('#').next().unwrap_or(work_url);
        let slug = path_part
            .trim_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path_part)
            .to_string();
        let dto: SeriesDto = self.trpc_query(
            client,
            "content.getSeriesBySlug",
            &SeriesSlug { slug },
        )?;
        let status = match dto.status.as_deref().map(|s| s.to_lowercase()).as_deref() {
            Some("ongoing") => WorkStatus::Ongoing,
            Some("completed") => WorkStatus::Completed,
            Some("hiatus") => WorkStatus::Hiatus,
            Some("cancelled") => WorkStatus::Cancelled,
            _ => WorkStatus::Unknown,
        };
        let genres = dto
            .genres
            .unwrap_or_default()
            .into_iter()
            .map(|g| g.name)
            .collect();
        Ok(Work {
            url: work_url.to_string(),
            title: dto.title,
            thumbnail_url: Some(Self::to_image(&dto.cover_url)),
            author: None,
            artist: None,
            description: dto.description,
            genres,
            status,
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let (path_part, series_id) = work_url
            .rsplit_once('#')
            .ok_or_else(|| ExtError::parse("MangaTime work_url missing #<seriesId>"))?;
        let slug = path_part
            .trim_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path_part);
        let dto: ChaptersDto = self.trpc_query(
            client,
            "content.getChapters",
            &ChaptersQuery {
                series_id: series_id.to_string(),
                limit: -1,
            },
        )?;
        Ok(dto
            .chapters
            .into_iter()
            .map(|c| {
                let num_str = match &c.number {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Number(n) => n.to_string(),
                    other => other.to_string(),
                };
                let name = match c.title.as_deref().filter(|t| !t.trim().is_empty()) {
                    Some(t) => format!("Chapter {num_str} - {t}"),
                    None => format!("Chapter {num_str}"),
                };
                Chapter {
                    url: format!("{slug}#{num_str}"),
                    name,
                    chapter_number: num_str.parse::<f32>().ok(),
                    scanlator: None,
                    date_text: c.published_at,
                    date_upload_ms: None,
                    locked: false,
                }
            })
            .collect())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let (slug, num_str) = chapter_url
            .rsplit_once('#')
            .ok_or_else(|| ExtError::parse("MangaTime chapter_url missing slug#num"))?;
        let chapter_number = num_str
            .parse::<f64>()
            .map(|v| v as i64)
            .map_err(|e| ExtError::parse(format!("bad chapter number: {e}")))?;
        let dto: PagesDto = self.trpc_query(
            client,
            "content.getChapterPages",
            &PagesQuery {
                series_slug: slug.to_string(),
                chapter_number,
            },
        )?;
        if !dto.is_unlocked {
            return Err(ExtError::new("locked", "Chapter is locked"));
        }
        Ok(dto
            .pages
            .into_iter()
            .enumerate()
            .map(|(i, img)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url: Self::to_image(&img),
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct TrpcResponse<T> {
    result: TrpcResult<T>,
}

#[derive(Debug, Deserialize)]
struct TrpcResult<T> {
    data: TrpcData<T>,
}

#[derive(Debug, Deserialize)]
struct TrpcData<T> {
    json: T,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchDto {
    page: u32,
    limit: u32,
    sort_by: String,
    sort_order: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    query: Option<String>,
}

#[derive(Debug, Serialize)]
struct SeriesSlug {
    slug: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChaptersQuery {
    series_id: String,
    limit: i32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PagesQuery {
    series_slug: String,
    chapter_number: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaListDto {
    #[serde(default)]
    results: Vec<MangaSeriesDto>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaSeriesDto {
    id: String,
    title: String,
    slug: String,
    cover_url: String,
    r#type: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesDto {
    title: String,
    cover_url: String,
    #[serde(default)]
    genres: Option<Vec<GenreDto>>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GenreDto {
    name: String,
}

#[derive(Debug, Deserialize)]
struct ChaptersDto {
    #[serde(default)]
    chapters: Vec<ChapterDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterDto {
    number: serde_json::Value,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PagesDto {
    #[serde(default)]
    pages: Vec<String>,
    #[serde(default = "default_true")]
    is_unlocked: bool,
}

fn default_true() -> bool {
    true
}

export_source!(MangaTime::new);
