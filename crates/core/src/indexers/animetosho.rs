//! AnimeTosho JSON feed. Mirrors nyaa (and others) with no Cloudflare in the
//! way, so it doubles as a fallback when nyaa is unreachable.

use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;

use super::{hash_from_magnet, IndexerId, SearchResult};
use crate::http::Http;

const FEED: &str = "https://animetosho.org/feed/json";

#[derive(Deserialize)]
struct Item {
    title: String,
    link: Option<String>,
    timestamp: Option<i64>,
    torrent_url: Option<String>,
    info_hash: Option<String>,
    magnet_uri: Option<String>,
    seeders: Option<u32>,
    leechers: Option<u32>,
    total_size: Option<u64>,
}

pub fn search_url(query: &str) -> String {
    format!("{FEED}?q={}", urlencoding::encode(query))
}

pub async fn search(http: &Http, query: &str) -> Result<Vec<SearchResult>> {
    let json = http
        .get_cached("animetosho", Duration::from_secs(2), &search_url(query), Duration::from_secs(10 * 60))
        .await?;
    parse_json(&json)
}

pub fn parse_json(json: &str) -> Result<Vec<SearchResult>> {
    let items: Vec<Item> = serde_json::from_str(json)?;
    Ok(items
        .into_iter()
        .map(|it| {
            let mut r = SearchResult::new(IndexerId::AnimeTosho, it.title);
            r.page_url = it.link;
            r.published = it.timestamp;
            r.torrent_url = it.torrent_url;
            r.seeders = it.seeders;
            r.leechers = it.leechers;
            r.size_bytes = it.total_size;
            r.info_hash = it
                .info_hash
                .filter(|h| h.len() == 40)
                .map(|h| h.to_ascii_lowercase())
                .or_else(|| it.magnet_uri.as_deref().and_then(hash_from_magnet));
            r.magnet = it.magnet_uri;
            r
        })
        .collect())
}
