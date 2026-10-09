//! AniList GraphQL API (https://graphql.anilist.co). No key needed; limit is
//! ~30-90 req/min, so requests are spaced 2s apart and cached for a day.

use std::time::Duration;

use anyhow::{bail, Result};
use serde::Deserialize;
use serde_json::json;

use super::{strip_html, MediaKind, MediaMeta, MetaSource};
use crate::http::Http;

const URL: &str = "https://graphql.anilist.co";
const INTERVAL: Duration = Duration::from_millis(2100);
const TTL: Duration = Duration::from_secs(24 * 3600);

const FIELDS: &str = "id title { romaji english native } synonyms format status episodes seasonYear \
    startDate { year } coverImage { extraLarge large } bannerImage description(asHtml: false)";

pub async fn search(http: &Http, query: &str) -> Result<Vec<MediaMeta>> {
    let q = format!(
        "query ($search: String) {{ Page(perPage: 10) {{ media(search: $search, type: ANIME, sort: SEARCH_MATCH) {{ {FIELDS} }} }} }}"
    );
    let body = json!({ "query": q, "variables": { "search": query } });
    parse_search(&http.post_json_cached("anilist", INTERVAL, URL, &body, TTL).await?)
}

pub async fn by_id(http: &Http, id: i64) -> Result<MediaMeta> {
    let q = format!("query ($id: Int) {{ Media(id: $id, type: ANIME) {{ {FIELDS} }} }}");
    let body = json!({ "query": q, "variables": { "id": id } });
    let text = http.post_json_cached("anilist", INTERVAL, URL, &body, TTL).await?;
    let r: Response<MediaData> = serde_json::from_str(&text)?;
    check_errors(&r.errors)?;
    match r.data.and_then(|d| d.media) {
        Some(m) => Ok(m.into_meta()),
        None => bail!("AniList: no anime with id {id}"),
    }
}

pub fn parse_search(text: &str) -> Result<Vec<MediaMeta>> {
    let r: Response<PageData> = serde_json::from_str(text)?;
    check_errors(&r.errors)?;
    Ok(r.data.map(|d| d.page.media.into_iter().map(Media::into_meta).collect()).unwrap_or_default())
}

fn check_errors(errors: &Option<Vec<GqlError>>) -> Result<()> {
    match errors.as_deref() {
        Some([first, ..]) => bail!("AniList: {}", first.message),
        _ => Ok(()),
    }
}

#[derive(Deserialize)]
struct Response<T> {
    data: Option<T>,
    errors: Option<Vec<GqlError>>,
}

#[derive(Deserialize)]
struct GqlError {
    message: String,
}

#[derive(Deserialize)]
struct PageData {
    #[serde(rename = "Page")]
    page: Page,
}

#[derive(Deserialize)]
struct Page {
    media: Vec<Media>,
}

#[derive(Deserialize)]
struct MediaData {
    #[serde(rename = "Media")]
    media: Option<Media>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: i64,
    title: Titles,
    #[serde(default)]
    synonyms: Vec<String>,
    format: Option<String>,
    status: Option<String>,
    episodes: Option<u32>,
    season_year: Option<u32>,
    start_date: Option<StartDate>,
    cover_image: Option<Cover>,
    banner_image: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct Titles {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Deserialize)]
struct StartDate {
    year: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cover {
    extra_large: Option<String>,
    large: Option<String>,
}

impl Media {
    fn into_meta(self) -> MediaMeta {
        let mut titles: Vec<String> = [self.title.romaji, self.title.english, self.title.native]
            .into_iter()
            .flatten()
            .chain(self.synonyms)
            .filter(|t| !t.trim().is_empty())
            .collect();
        titles.dedup();
        let title = if titles.is_empty() { format!("AniList #{}", self.id) } else { titles.remove(0) };
        let kind = if self.format.as_deref() == Some("MOVIE") { MediaKind::Movie } else { MediaKind::Anime };
        MediaMeta {
            source: MetaSource::Anilist,
            id: self.id,
            kind,
            title,
            alt_titles: titles,
            year: self.season_year.or(self.start_date.and_then(|d| d.year)),
            format: self.format,
            status: self.status,
            episodes: self.episodes,
            cover_url: self.cover_image.and_then(|c| c.extra_large.or(c.large)),
            banner_url: self.banner_image,
            description: self.description.map(|d| strip_html(&d)),
        }
    }
}
