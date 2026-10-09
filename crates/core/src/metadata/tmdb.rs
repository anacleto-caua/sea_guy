//! TMDB (themoviedb.org) for movies and live-action series. Needs a free key:
//! either a v3 API key or a v4 read access token (starts with "eyJ").

use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;

use super::{MediaKind, MediaMeta, MetaSource};
use crate::http::Http;

const API: &str = "https://api.themoviedb.org/3";
const IMG: &str = "https://image.tmdb.org/t/p";
const INTERVAL: Duration = Duration::from_millis(300);
const TTL: Duration = Duration::from_secs(24 * 3600);

pub async fn search(http: &Http, key: &str, kind: MediaKind, query: &str, year: Option<u32>) -> Result<Vec<MediaMeta>> {
    let (path, year_param) = match kind {
        MediaKind::Movie => ("search/movie", "year"),
        _ => ("search/tv", "first_air_date_year"),
    };
    let mut url = format!("{API}/{path}?query={}&include_adult=false", urlencoding::encode(query));
    if let Some(y) = year {
        url.push_str(&format!("&{year_param}={y}"));
    }
    parse_search(&get(http, key, &url).await?, kind)
}

pub async fn by_id(http: &Http, key: &str, kind: MediaKind, id: i64) -> Result<MediaMeta> {
    let path = if kind == MediaKind::Movie { "movie" } else { "tv" };
    let text = get(http, key, &format!("{API}/{path}/{id}?")).await?;
    let item: Item = serde_json::from_str(&text)?;
    Ok(item.into_meta(kind))
}

async fn get(http: &Http, key: &str, url: &str) -> Result<String> {
    // v4 tokens are JWTs and go in a header; v3 keys go in the query string.
    if key.starts_with("eyJ") {
        http.get_cached_with_bearer("tmdb", INTERVAL, url, key, TTL).await
    } else {
        http.get_cached("tmdb", INTERVAL, &format!("{url}&api_key={key}"), TTL).await
    }
}

pub fn parse_search(text: &str, kind: MediaKind) -> Result<Vec<MediaMeta>> {
    let r: SearchResponse = serde_json::from_str(text)?;
    Ok(r.results.into_iter().map(|i| i.into_meta(kind)).collect())
}

#[derive(Deserialize)]
struct SearchResponse {
    results: Vec<Item>,
}

/// Movie and TV results share most fields under different names.
#[derive(Deserialize)]
struct Item {
    id: i64,
    title: Option<String>,
    name: Option<String>,
    original_title: Option<String>,
    original_name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    status: Option<String>,
    number_of_episodes: Option<u32>,
}

impl Item {
    fn into_meta(self, kind: MediaKind) -> MediaMeta {
        let title = self.title.or(self.name).unwrap_or_else(|| format!("TMDB #{}", self.id));
        let alt = self.original_title.or(self.original_name).filter(|o| *o != title);
        let date = self.release_date.or(self.first_air_date);
        MediaMeta {
            source: MetaSource::Tmdb,
            id: self.id,
            kind: if kind == MediaKind::Movie { MediaKind::Movie } else { MediaKind::Series },
            title,
            alt_titles: alt.into_iter().collect(),
            year: date.as_deref().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
            format: Some(if kind == MediaKind::Movie { "MOVIE" } else { "TV" }.into()),
            status: self.status,
            episodes: if kind == MediaKind::Movie { Some(1) } else { self.number_of_episodes },
            cover_url: self.poster_path.map(|p| format!("{IMG}/w500{p}")),
            banner_url: self.backdrop_path.map(|p| format!("{IMG}/w1280{p}")),
            description: self.overview.filter(|o| !o.is_empty()),
        }
    }
}
