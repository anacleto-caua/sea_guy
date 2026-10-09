//! Cinemeta (Stremio's public catalog of IMDb titles): movies and live-action
//! series with posters and descriptions, no API key. Used when TMDB has no key.

use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::{MediaKind, MediaMeta, MetaSource};
use crate::http::Http;

const API: &str = "https://v3-cinemeta.strem.io";
const INTERVAL: Duration = Duration::from_millis(500);
const TTL: Duration = Duration::from_secs(24 * 3600);

fn kind_path(kind: MediaKind) -> &'static str {
    if kind == MediaKind::Movie { "movie" } else { "series" }
}

pub async fn search(http: &Http, kind: MediaKind, query: &str) -> Result<Vec<MediaMeta>> {
    let url = format!("{API}/catalog/{}/top/search={}.json", kind_path(kind), urlencoding::encode(query.trim()));
    parse_search(&http.get_cached("cinemeta", INTERVAL, &url, TTL).await?, kind)
}

/// Full entry (description, episode count) by numeric IMDb id.
pub async fn by_id(http: &Http, kind: MediaKind, id: i64) -> Result<MediaMeta> {
    let url = format!("{API}/meta/{}/{}.json", kind_path(kind), imdb_tt(id));
    parse_meta(&http.get_cached("cinemeta", INTERVAL, &url, TTL).await?, kind)
}

/// 213847 → "tt0213847" (IMDb pads to at least 7 digits).
pub fn imdb_tt(id: i64) -> String {
    format!("tt{id:07}")
}

pub fn imdb_number(tt: &str) -> Option<i64> {
    tt.strip_prefix("tt")?.parse().ok()
}

pub fn parse_search(text: &str, kind: MediaKind) -> Result<Vec<MediaMeta>> {
    let r: SearchResponse = serde_json::from_str(text)?;
    Ok(r.metas.into_iter().filter_map(|m| m.into_meta(kind)).collect())
}

pub fn parse_meta(text: &str, kind: MediaKind) -> Result<MediaMeta> {
    let r: MetaResponse = serde_json::from_str(text)?;
    r.meta.and_then(|m| m.into_meta(kind)).context("Cinemeta: no such title")
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    metas: Vec<Item>,
}

#[derive(Deserialize)]
struct MetaResponse {
    meta: Option<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    id: String,
    imdb_id: Option<String>,
    name: Option<String>,
    #[serde(rename = "releaseInfo")]
    release_info: Option<String>,
    year: Option<serde_json::Value>,
    poster: Option<String>,
    background: Option<String>,
    description: Option<String>,
    status: Option<String>,
    #[serde(default)]
    videos: Vec<Video>,
}

#[derive(Deserialize)]
struct Video {
    season: Option<u32>,
}

impl Item {
    fn into_meta(self, kind: MediaKind) -> Option<MediaMeta> {
        let id = self.imdb_id.as_deref().and_then(imdb_number).or_else(|| imdb_number(&self.id))?;
        let title = self.name.filter(|n| !n.trim().is_empty())?;
        // "2000", "2008-2013", "2019–" ; `year` is sometimes a string, sometimes a number.
        let year_text = self.release_info.or_else(|| self.year.map(|y| y.to_string().trim_matches('"').to_string()));
        let year = year_text.as_deref().and_then(|y| y.get(..4)).and_then(|y| y.parse().ok());
        let series = kind != MediaKind::Movie;
        let episodes = if series {
            let n = self.videos.iter().filter(|v| v.season.unwrap_or(0) > 0).count() as u32;
            (n > 0).then_some(n)
        } else {
            Some(1)
        };
        let status = self.status.or_else(|| {
            let open_ended = year_text.as_deref().is_some_and(|y| y.ends_with('-') || y.ends_with('–'));
            series.then(|| if open_ended { "RELEASING" } else { "FINISHED" }.to_string())
        });
        Some(MediaMeta {
            source: MetaSource::Imdb,
            id,
            kind: if series { MediaKind::Series } else { MediaKind::Movie },
            title,
            alt_titles: Vec::new(),
            year,
            format: Some(if series { "TV" } else { "MOVIE" }.into()),
            status,
            episodes,
            cover_url: self.poster,
            banner_url: self.background,
            description: self.description.filter(|d| !d.trim().is_empty()),
        })
    }
}
