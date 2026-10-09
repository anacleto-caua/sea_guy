//! Built-in public indexers with JSON APIs, mainly for movies and TV.
//! Each has a pure `parse_*` (tested on fixtures) and a search wrapper.
//! Sites that need HTML scraping behind Cloudflare are left out on purpose:
//! they break constantly. Knaben is a meta-search, so it covers many of them.

use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use super::{hash_from_magnet, magnet_from_hash, IndexerId, Scope, SearchResult};
use crate::http::Http;

const INTERVAL: Duration = Duration::from_millis(1500);
const TTL: Duration = Duration::from_secs(10 * 60);

/// Trackers added to magnets built from a bare info hash.
const TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
];

fn with_hash(mut r: SearchResult, hash: &str) -> SearchResult {
    let hash = hash.to_ascii_lowercase();
    if hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit()) && hash != "0".repeat(40) {
        r.magnet = Some(magnet_from_hash(&hash, &r.title, TRACKERS));
        r.info_hash = Some(hash);
    }
    r
}

fn rfc3339(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp())
}

// ------------------------------------------------------------------ YTS

const YTS_API: &str = "https://movies-api.accel.li/api/v2/list_movies.json";

pub async fn yts(http: &Http, query: &str) -> Result<Vec<SearchResult>> {
    let url = format!("{YTS_API}?query_term={}&limit=20", urlencoding::encode(query));
    parse_yts(&http.get_cached("yts", INTERVAL, &url, TTL).await?)
}

#[derive(Deserialize)]
struct YtsResponse {
    data: YtsData,
}
#[derive(Deserialize)]
struct YtsData {
    #[serde(default)]
    movies: Vec<YtsMovie>,
}
#[derive(Deserialize)]
struct YtsMovie {
    title: String,
    year: Option<u32>,
    url: Option<String>,
    #[serde(default)]
    torrents: Vec<YtsTorrent>,
}
#[derive(Deserialize)]
struct YtsTorrent {
    hash: String,
    quality: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    video_codec: Option<String>,
    seeds: Option<u32>,
    peers: Option<u32>,
    size_bytes: Option<u64>,
    date_uploaded_unix: Option<i64>,
}

/// YTS has no release names; build a scene-style one the parser understands:
/// "Title 2010 1080p BluRay x265-YTS".
pub fn parse_yts(text: &str) -> Result<Vec<SearchResult>> {
    let r: YtsResponse = serde_json::from_str(text)?;
    let mut out = Vec::new();
    for m in r.data.movies {
        for t in m.torrents {
            let source = match t.kind.as_deref() {
                Some("bluray") => "BluRay",
                Some("web") => "WEB-DL",
                _ => "",
            };
            let parts = [
                Some(m.title.clone()),
                m.year.map(|y| y.to_string()),
                t.quality.clone(),
                Some(source.to_string()).filter(|s| !s.is_empty()),
                t.video_codec.clone(),
            ];
            let name = format!("{}-YTS", parts.into_iter().flatten().collect::<Vec<_>>().join(" "));
            let mut res = SearchResult::new(IndexerId::Yts, name);
            res.page_url = m.url.clone();
            res.size_bytes = t.size_bytes;
            res.seeders = t.seeds;
            res.leechers = t.peers;
            res.published = t.date_uploaded_unix;
            out.push(with_hash(res, &t.hash));
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ The Pirate Bay (apibay)

const APIBAY: &str = "https://apibay.org/q.php";

/// apibay categories: 200 = all video (movies + TV), 0 = everything.
pub fn apibay_category(scope: Scope) -> u32 {
    match scope {
        Scope::All => 0,
        _ => 200,
    }
}

pub async fn apibay(http: &Http, query: &str, scope: Scope) -> Result<Vec<SearchResult>> {
    let url = format!("{APIBAY}?q={}&cat={}", urlencoding::encode(query), apibay_category(scope));
    parse_apibay(&http.get_cached("apibay", INTERVAL, &url, TTL).await?)
}

#[derive(Deserialize)]
struct ApibayItem {
    id: String,
    name: String,
    info_hash: String,
    seeders: String,
    leechers: String,
    size: String,
    added: String,
}

pub fn parse_apibay(text: &str) -> Result<Vec<SearchResult>> {
    let items: Vec<ApibayItem> = serde_json::from_str(text)?;
    Ok(items
        .into_iter()
        // No results comes back as a single placeholder row with id 0.
        .filter(|i| i.id != "0")
        .map(|i| {
            let mut r = SearchResult::new(IndexerId::Apibay, i.name);
            r.page_url = Some(format!("https://thepiratebay.org/description.php?id={}", i.id));
            r.seeders = i.seeders.parse().ok();
            r.leechers = i.leechers.parse().ok();
            r.size_bytes = i.size.parse().ok();
            r.published = i.added.parse().ok().filter(|t: &i64| *t > 0);
            with_hash(r, &i.info_hash)
        })
        .collect())
}

// ------------------------------------------------------------------ Knaben (meta-search)

const KNABEN: &str = "https://api.knaben.org/v1";

/// Knaben category ids: 3000000 movies, 2000000 TV, 6000000 anime.
pub fn knaben_categories(scope: Scope) -> Vec<u32> {
    match scope {
        Scope::Movies => vec![3000000],
        Scope::Tv => vec![2000000],
        Scope::Anime => vec![6000000],
        Scope::All => vec![],
    }
}

pub async fn knaben(http: &Http, query: &str, scope: Scope) -> Result<Vec<SearchResult>> {
    let mut body = json!({
        "query": query,
        "search_type": "100%",
        "search_field": "title",
        "size": 50,
        "order_by": "seeders",
        "order_direction": "desc",
        "hide_unsafe": true,
        "hide_xxx": true,
    });
    let cats = knaben_categories(scope);
    if !cats.is_empty() {
        body["categories"] = json!(cats);
    }
    parse_knaben(&http.post_json_cached("knaben", INTERVAL, KNABEN, &body, TTL).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KnabenResponse {
    #[serde(default)]
    hits: Vec<KnabenHit>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KnabenHit {
    title: String,
    hash: Option<String>,
    magnet_url: Option<String>,
    bytes: Option<u64>,
    seeders: Option<u32>,
    peers: Option<u32>,
    date: Option<String>,
    details: Option<String>,
    tracker: Option<String>,
}

pub fn parse_knaben(text: &str) -> Result<Vec<SearchResult>> {
    let r: KnabenResponse = serde_json::from_str(text)?;
    Ok(r.hits
        .into_iter()
        .map(|h| {
            let mut r = SearchResult::new(IndexerId::Knaben, h.title);
            if let Some(t) = h.tracker {
                r.indexer_name = format!("knaben/{t}");
            }
            r.page_url = h.details;
            r.size_bytes = h.bytes;
            r.seeders = h.seeders;
            r.leechers = h.peers;
            r.published = h.date.as_deref().and_then(rfc3339);
            match (h.magnet_url, h.hash) {
                (Some(m), _) if m.starts_with("magnet:") => {
                    r.info_hash = hash_from_magnet(&m);
                    r.magnet = Some(m);
                    r
                }
                (_, Some(hash)) => with_hash(r, &hash),
                _ => r,
            }
        })
        .collect())
}

// ------------------------------------------------------------------ BitSearch

const BITSEARCH: &str = "https://bitsearch.to/api/v1/search";

pub async fn bitsearch(http: &Http, query: &str) -> Result<Vec<SearchResult>> {
    let url = format!("{BITSEARCH}?q={}", urlencoding::encode(query));
    parse_bitsearch(&http.get_cached("bitsearch", INTERVAL, &url, TTL).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BitsearchResponse {
    #[serde(default)]
    results: Vec<BitsearchItem>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BitsearchItem {
    id: Option<String>,
    infohash: String,
    title: String,
    size: Option<u64>,
    seeders: Option<u32>,
    leechers: Option<u32>,
    updated_at: Option<String>,
}

pub fn parse_bitsearch(text: &str) -> Result<Vec<SearchResult>> {
    let r: BitsearchResponse = serde_json::from_str(text)?;
    Ok(r.results
        .into_iter()
        .map(|i| {
            let mut r = SearchResult::new(IndexerId::BitSearch, i.title);
            r.page_url = i.id.map(|id| format!("https://bitsearch.to/torrent/{id}"));
            r.size_bytes = i.size;
            r.seeders = i.seeders;
            r.leechers = i.leechers;
            r.published = i.updated_at.as_deref().and_then(rfc3339);
            with_hash(r, &i.infohash)
        })
        .collect())
}

// ------------------------------------------------------------------ Torrents-CSV

const TORRENTS_CSV: &str = "https://torrents-csv.com/service/search";

pub async fn torrents_csv(http: &Http, query: &str) -> Result<Vec<SearchResult>> {
    let url = format!("{TORRENTS_CSV}?q={}&size=50", urlencoding::encode(query));
    parse_torrents_csv(&http.get_cached("torrents-csv", INTERVAL, &url, TTL).await?)
}

#[derive(Deserialize)]
struct TcsvResponse {
    #[serde(default)]
    torrents: Vec<TcsvItem>,
}
#[derive(Deserialize)]
struct TcsvItem {
    infohash: String,
    name: String,
    size_bytes: Option<u64>,
    created_unix: Option<i64>,
    seeders: Option<u32>,
    leechers: Option<u32>,
}

pub fn parse_torrents_csv(text: &str) -> Result<Vec<SearchResult>> {
    let r: TcsvResponse = serde_json::from_str(text)?;
    Ok(r.torrents
        .into_iter()
        .map(|i| {
            let mut r = SearchResult::new(IndexerId::TorrentsCsv, i.name);
            r.size_bytes = i.size_bytes;
            r.seeders = i.seeders;
            r.leechers = i.leechers;
            r.published = i.created_unix;
            with_hash(r, &i.infohash)
        })
        .collect())
}
