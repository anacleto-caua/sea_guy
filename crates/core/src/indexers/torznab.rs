//! Generic Torznab indexers (the API Jackett, Prowlarr and many trackers
//! expose). Configured by the user in Settings: URL + API key + categories.

use std::time::Duration;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::{hash_from_magnet, IndexerId, Scope, SearchResult};
use crate::http::Http;

const INTERVAL: Duration = Duration::from_secs(2);
const TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TorznabIndexer {
    pub name: String,
    /// Endpoint, e.g. `http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/`.
    pub url: String,
    pub api_key: String,
    pub enabled: bool,
    /// Newznab category ids per scope (2000 movies, 5000 TV, 5070 anime).
    pub movie_categories: Vec<u32>,
    pub tv_categories: Vec<u32>,
    pub anime_categories: Vec<u32>,
}

impl Default for TorznabIndexer {
    fn default() -> Self {
        Self {
            name: String::new(),
            url: String::new(),
            api_key: String::new(),
            enabled: true,
            movie_categories: vec![2000],
            tv_categories: vec![5000],
            anime_categories: vec![5070],
        }
    }
}

impl TorznabIndexer {
    pub fn categories_for(&self, scope: Scope) -> Vec<u32> {
        let mut c = match scope {
            Scope::Movies => self.movie_categories.clone(),
            Scope::Tv => self.tv_categories.clone(),
            Scope::Anime => self.anime_categories.clone(),
            Scope::All => Vec::new(), // no filter
        };
        c.sort_unstable();
        c.dedup();
        c
    }
}

fn base(ix: &TorznabIndexer) -> String {
    let sep = if ix.url.contains('?') { '&' } else { '?' };
    format!("{}{sep}apikey={}", ix.url.trim(), urlencoding::encode(&ix.api_key))
}

pub fn search_url(ix: &TorznabIndexer, query: &str, cats: &[u32]) -> String {
    let mut url = format!("{}&t=search&q={}", base(ix), urlencoding::encode(query));
    if !cats.is_empty() {
        let list: Vec<String> = cats.iter().map(u32::to_string).collect();
        url.push_str(&format!("&cat={}", list.join(",")));
    }
    url
}

pub async fn search(http: &Http, ix: &TorznabIndexer, query: &str, cats: &[u32]) -> Result<Vec<SearchResult>> {
    if ix.url.trim().is_empty() {
        bail!("no URL set");
    }
    let url = search_url(ix, query, cats);
    // Key the cache without the API key so it isn't stored in the database.
    let key = format!("torznab {} {} {:?}", ix.url, query, cats);
    let xml = http.fetch_cached("torznab", INTERVAL, &key, TTL, |c| c.get(&url)).await?;
    parse(&xml, &ix.name)
}

/// Check URL/key by asking for the indexer's capabilities.
pub async fn test(http: &Http, ix: &TorznabIndexer) -> Result<()> {
    let url = format!("{}&t=caps", base(ix));
    let text = http.send("torznab", INTERVAL, |c| c.get(&url)).await?.text().await?;
    if let Some(msg) = error_message(&text) {
        bail!("{msg}");
    }
    if !text.contains("<caps") {
        bail!("response doesn't look like a Torznab endpoint");
    }
    Ok(())
}

/// Torznab reports errors as `<error code=".." description=".."/>` with HTTP 200.
fn error_message(xml: &str) -> Option<String> {
    let start = xml.find("<error")?;
    let tag = &xml[start..xml[start..].find('>').map(|e| start + e).unwrap_or(xml.len())];
    let desc = tag.split("description=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("indexer error");
    Some(desc.to_string())
}

pub fn parse(xml: &str, indexer_name: &str) -> Result<Vec<SearchResult>> {
    if let Some(msg) = error_message(xml) {
        bail!("{msg}");
    }
    let channel = rss::Channel::read_from(xml.as_bytes())?;
    let mut out = Vec::new();
    for item in channel.items() {
        let Some(title) = item.title() else { continue };
        let attr = |name: &str| -> Option<String> {
            item.extensions()
                .get("torznab")?
                .get("attr")?
                .iter()
                .find(|e| e.attrs().get("name").map(String::as_str) == Some(name))
                .and_then(|e| e.attrs().get("value").cloned())
        };

        let mut r = SearchResult::new(IndexerId::Torznab, title.to_string());
        r.indexer_name = indexer_name.to_string();
        r.page_url = item.comments().or(item.guid().map(|g| g.value())).map(str::to_string);
        r.published = item
            .pub_date()
            .and_then(|d| chrono::DateTime::parse_from_rfc2822(d).ok())
            .map(|d| d.timestamp());
        r.size_bytes = attr("size")
            .and_then(|s| s.parse().ok())
            .or_else(|| item.enclosure().and_then(|e| e.length().parse().ok()));
        r.seeders = attr("seeders").and_then(|s| s.parse().ok());
        let peers: Option<u32> = attr("peers").and_then(|s| s.parse().ok());
        r.leechers = attr("leechers")
            .and_then(|s| s.parse().ok())
            .or_else(|| peers.zip(r.seeders).map(|(p, s)| p.saturating_sub(s)));

        // The link is either a magnet or a .torrent download URL.
        let link = item.link().map(str::to_string).or_else(|| item.enclosure().map(|e| e.url().to_string()));
        let magnet = attr("magneturl").or_else(|| link.clone().filter(|l| l.starts_with("magnet:")));
        r.torrent_url = link.filter(|l| !l.starts_with("magnet:"));
        r.info_hash = attr("infohash")
            .map(|h| h.to_ascii_lowercase())
            .filter(|h| h.len() == 40)
            .or_else(|| magnet.as_deref().and_then(hash_from_magnet));
        r.magnet = magnet;
        out.push(r);
    }
    Ok(out)
}
