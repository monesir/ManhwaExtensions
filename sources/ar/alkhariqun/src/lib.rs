use manhwa_ext_sdk::html::{resolve_url, selector};
use manhwa_ext_sdk::{
    Chapter, ExtError, HttpClient, HttpRequest, Page, PagedWorks, SearchQuery, Source,
    SourceManifest, Work, WorkStatus, export_source,
};
use scraper::Html;
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct Alkhariqun;

impl Alkhariqun {
    const BASE_URL: &'static str = "https://skrolls.alkhariqun.com";

    pub fn new() -> Self {
        Self
    }

    fn inertia_props<T: for<'de> Deserialize<'de>>(
        &self,
        client: &dyn HttpClient,
        url: &str,
    ) -> Result<T, ExtError> {
        let resp = client.execute(
            HttpRequest::get(url).header("Referer", format!("{}/", Self::BASE_URL)),
        )?;
        if resp.status >= 400 {
            return Err(ExtError::network(format!(
                "Alkhariqun returned HTTP {}",
                resp.status
            )));
        }
        let doc = Html::parse_document(&resp.body);
        let sel = selector("#app").ok_or_else(|| ExtError::parse("invalid #app selector"))?;
        let data_page = doc
            .select(&sel)
            .next()
            .and_then(|el| el.value().attr("data-page"))
            .ok_or_else(|| ExtError::parse("Alkhariqun #app[data-page] not found"))?;
        let page: InertiaPage<T> = serde_json::from_str(data_page)
            .map_err(|e| ExtError::parse(format!("Alkhariqun inertia JSON error: {e}")))?;
        Ok(page.props)
    }
}

impl Source for Alkhariqun {
    fn manifest(&self) -> SourceManifest {
        SourceManifest {
            id: "ar.alkhariqun".to_string(),
            name: "Alkhariqun".to_string(),
            lang: "ar".to_string(),
            base_url: Self::BASE_URL.to_string(),
            version_code: 1,
            version: "0.1.0".to_string(),
            nsfw: false,
            template: None,
            supports_latest: false,
            supports_search: true,
            icon_url: None,
        }
    }

    fn popular(&self, client: &dyn HttpClient, page: u32) -> Result<PagedWorks, ExtError> {
        let url = format!("{}/comics?page={}", Self::BASE_URL, page.max(1));
        let props: ComicsProps = self.inertia_props(client, &url)?;
        let has_next_page = props.comics.meta.current_page < props.comics.meta.last_page;
        let items = props
            .comics
            .data
            .into_iter()
            .map(|c| Work {
                url: format!("/comics/{}", c.slug),
                title: c.title,
                thumbnail_url: c.featured_image.map(|i| i.path),
                author: c.author,
                genres: c
                    .categories
                    .unwrap_or_default()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
                status: WorkStatus::Unknown,
                ..Default::default()
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn search(&self, client: &dyn HttpClient, query: &SearchQuery) -> Result<PagedWorks, ExtError> {
        let page = query.page.max(1);
        let mut url = format!("{}/comics?page={page}", Self::BASE_URL);
        if !query.query.trim().is_empty() {
            let encoded: String =
                url::form_urlencoded::byte_serialize(query.query.trim().as_bytes()).collect();
            url.push_str(&format!("&title={encoded}"));
        }
        let props: ComicsProps = self.inertia_props(client, &url)?;
        let has_next_page = props.comics.meta.current_page < props.comics.meta.last_page;
        let items = props
            .comics
            .data
            .into_iter()
            .map(|c| Work {
                url: format!("/comics/{}", c.slug),
                title: c.title,
                thumbnail_url: c.featured_image.map(|i| i.path),
                author: c.author,
                ..Default::default()
            })
            .collect();
        Ok(PagedWorks {
            items,
            has_next_page,
        })
    }

    fn work_details(&self, client: &dyn HttpClient, work_url: &str) -> Result<Work, ExtError> {
        let full_url =
            resolve_url(Self::BASE_URL, work_url).unwrap_or_else(|| work_url.to_string());
        let props: ComicProps = self.inertia_props(client, &full_url)?;
        let c = props.comic;
        let description = c.description.map(|html| {
            let frag = Html::parse_fragment(&html);
            frag.root_element()
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        });
        Ok(Work {
            url: format!("/comics/{}", c.slug),
            title: c.title,
            thumbnail_url: c.featured_image.map(|i| i.path),
            author: c.author,
            artist: None,
            description,
            genres: c.categories.into_iter().map(|cat| cat.name).collect(),
            status: WorkStatus::Unknown,
        })
    }

    fn chapter_list(
        &self,
        client: &dyn HttpClient,
        work_url: &str,
    ) -> Result<Vec<Chapter>, ExtError> {
        let full_url =
            resolve_url(Self::BASE_URL, work_url).unwrap_or_else(|| work_url.to_string());
        let props: ComicProps = self.inertia_props(client, &full_url)?;
        let comic_slug = props.comic.slug;
        Ok(props
            .comic
            .chapters
            .into_iter()
            .map(|ch| Chapter {
                url: format!("/comics/{comic_slug}/chapters/{}", ch.slug),
                name: ch.title,
                chapter_number: Some(ch.number),
                scanlator: None,
                date_text: ch.publish_at,
                date_upload_ms: None,
                locked: false,
            })
            .collect())
    }

    fn page_list(&self, client: &dyn HttpClient, chapter_url: &str) -> Result<Vec<Page>, ExtError> {
        let full_url =
            resolve_url(Self::BASE_URL, chapter_url).unwrap_or_else(|| chapter_url.to_string());
        let props: ChapterProps = self.inertia_props(client, &full_url)?;
        Ok(props
            .chapter_images
            .into_iter()
            .enumerate()
            .map(|(i, path)| {
                let mut headers = BTreeMap::new();
                headers.insert("Referer".to_string(), format!("{}/", Self::BASE_URL));
                Page {
                    index: i as u32,
                    image_url: format!("{}/storage/{path}", Self::BASE_URL),
                    headers,
                }
            })
            .collect())
    }
}

#[derive(Debug, Deserialize)]
struct InertiaPage<T> {
    props: T,
}

#[derive(Debug, Deserialize)]
struct ComicsProps {
    comics: Paginated,
}

#[derive(Debug, Deserialize)]
struct Paginated {
    #[serde(default)]
    data: Vec<ComicListDto>,
    meta: PaginationMeta,
}

#[derive(Debug, Deserialize)]
struct PaginationMeta {
    current_page: u32,
    last_page: u32,
}

#[derive(Debug, Deserialize)]
struct ImageDto {
    path: String,
}

#[derive(Debug, Deserialize)]
struct ComicListDto {
    slug: String,
    title: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    categories: Option<String>,
    #[serde(default)]
    featured_image: Option<ImageDto>,
}

#[derive(Debug, Deserialize)]
struct ComicProps {
    comic: ComicDto,
}

#[derive(Debug, Deserialize)]
struct ComicDto {
    slug: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    categories: Vec<ComicCategoryDto>,
    #[serde(default)]
    chapters: Vec<ChapterDto>,
    #[serde(default)]
    featured_image: Option<ImageDto>,
}

#[derive(Debug, Deserialize)]
struct ComicCategoryDto {
    name: String,
}

#[derive(Debug, Deserialize)]
struct ChapterDto {
    slug: String,
    title: String,
    number: f32,
    #[serde(default)]
    publish_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterProps {
    #[serde(default)]
    chapter_images: Vec<String>,
}

export_source!(Alkhariqun::new);
