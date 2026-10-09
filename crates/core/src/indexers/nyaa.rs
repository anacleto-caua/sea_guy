//! nyaa.si via its RSS feed (`?page=rss`). The RSS endpoint is lightweight and
//! far less likely to be blocked than scraping HTML pages.

use std::time::Duration;

use anyhow::Result;

use super::{magnet_from_hash, IndexerId, SearchResult};
use crate::http::Http;

const BASE: &str = "https://nyaa.si/";
const TRACKERS: &[&str] = &[
    "http://nyaa.tracker.wf:7777/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://exodus.desync.com:6969/announce",
];

pub fn search_url(query: &str) -> String {
    // c=1_0: all anime, f=0: no filter.
    format!("{BASE}?page=rss&c=1_0&f=0&q={}", urlencoding::encode(query))
}

pub async fn search(http: &Http, query: &str) -> Result<Vec<SearchResult>> {
    let xml = http
        .get_cached("nyaa", Duration::from_secs(3), &search_url(query), Duration::from_secs(10 * 60))
        .await?;
    parse_rss(&xml)
}

pub fn parse_rss(xml: &str) -> Result<Vec<SearchResult>> {
    let channel = rss::Channel::read_from(xml.as_bytes())?;
    let mut out = Vec::new();
    for item in channel.items() {
        let Some(title) = item.title() else { continue };
        let ext = |name: &str| -> Option<&str> {
            item.extensions().get("nyaa")?.get(name)?.first()?.value()
        };

        let mut r = SearchResult::new(IndexerId::Nyaa, title.to_string());
        r.torrent_url = item.link().map(str::to_string);
        r.page_url = item.guid().map(|g| g.value().to_string());
        r.seeders = ext("seeders").and_then(|v| v.parse().ok());
        r.leechers = ext("leechers").and_then(|v| v.parse().ok());
        r.size_bytes = ext("size").and_then(parse_size);
        r.published = item
            .pub_date()
            .and_then(|d| chrono::DateTime::parse_from_rfc2822(d).ok())
            .map(|d| d.timestamp());
        if let Some(hash) = ext("infoHash") {
            let hash = hash.to_ascii_lowercase();
            r.magnet = Some(magnet_from_hash(&hash, title, TRACKERS));
            r.info_hash = Some(hash);
        }
        out.push(r);
    }
    Ok(out)
}

/// "1.4 GiB" → bytes.
pub fn parse_size(s: &str) -> Option<u64> {
    let (num, unit) = s.trim().split_once(' ')?;
    let n: f64 = num.parse().ok()?;
    let mult = match unit {
        "B" | "Bytes" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((n * mult) as u64)
}
