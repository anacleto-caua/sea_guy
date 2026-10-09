//! Torrent sources. Each indexer has a pure `parse_*` function (tested on
//! fixtures) and a thin fetch wrapper that goes through [`Http`].

pub mod animetosho;
pub mod nyaa;
pub mod torznab;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::http::Http;
use crate::parser::{self, Release};
use crate::scoring::{self, Profile};
pub use torznab::TorznabIndexer;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexerId {
    Nyaa,
    AnimeTosho,
    Torznab,
}

impl IndexerId {
    fn default_name(self) -> &'static str {
        match self {
            IndexerId::Nyaa => "nyaa",
            IndexerId::AnimeTosho => "animetosho",
            IndexerId::Torznab => "torznab",
        }
    }
}

/// What kind of content a search is for; picks indexers and categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    Anime,
    Movies,
    Tv,
    All,
}

impl Scope {
    /// nyaa/AnimeTosho are anime trackers; skip them for movie/TV searches.
    fn uses_anime_sites(self) -> bool {
        matches!(self, Scope::Anime | Scope::All)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub indexer: IndexerId,
    /// Display name of the source ("nyaa", or a Torznab indexer's name).
    pub indexer_name: String,
    pub title: String,
    /// Lowercase hex v1 info hash, used to dedupe across indexers.
    pub info_hash: Option<String>,
    pub magnet: Option<String>,
    pub torrent_url: Option<String>,
    pub page_url: Option<String>,
    pub size_bytes: Option<u64>,
    pub seeders: Option<u32>,
    pub leechers: Option<u32>,
    /// Unix seconds.
    pub published: Option<i64>,
    pub release: Release,
    pub score: i32,
}

impl SearchResult {
    pub fn new(indexer: IndexerId, title: String) -> Self {
        let release = parser::parse(&title);
        Self {
            indexer,
            indexer_name: indexer.default_name().to_string(),
            title,
            info_hash: None,
            magnet: None,
            torrent_url: None,
            page_url: None,
            size_bytes: None,
            seeders: None,
            leechers: None,
            published: None,
            release,
            score: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexerError {
    pub indexer: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub errors: Vec<IndexerError>,
}

/// Query every relevant indexer concurrently; one failing source doesn't
/// fail the search. `torznab` are the user's extra indexers (disabled ones skipped).
pub async fn search(http: &Http, query: &str, profile: &Profile, scope: Scope, torznab: &[TorznabIndexer]) -> SearchResponse {
    type Fetch<'a> = futures::future::BoxFuture<'a, (String, anyhow::Result<Vec<SearchResult>>)>;
    let mut fetches: Vec<Fetch> = Vec::new();
    if scope.uses_anime_sites() {
        fetches.push(Box::pin(async move { ("nyaa".to_string(), nyaa::search(http, query).await) }));
        fetches.push(Box::pin(async move { ("animetosho".to_string(), animetosho::search(http, query).await) }));
    }
    for ix in torznab.iter().filter(|i| i.enabled) {
        let cats = ix.categories_for(scope);
        fetches.push(Box::pin(async move { (ix.name.clone(), torznab::search(http, ix, query, &cats).await) }));
    }

    let mut resp = SearchResponse::default();
    let mut lists = Vec::new();
    for (indexer, r) in futures::future::join_all(fetches).await {
        match r {
            Ok(list) => lists.push(list),
            Err(e) => resp.errors.push(IndexerError { indexer, message: format!("{e:#}") }),
        }
    }
    resp.results = rank(merge(lists), profile);
    resp
}

/// Dedupe by info hash (AnimeTosho mirrors nyaa). Earlier lists win, but the
/// higher seeder count and any missing magnet/size are kept.
pub fn merge(lists: Vec<Vec<SearchResult>>) -> Vec<SearchResult> {
    let mut out: Vec<SearchResult> = Vec::new();
    let mut by_hash: HashMap<String, usize> = HashMap::new();
    for r in lists.into_iter().flatten() {
        let Some(hash) = r.info_hash.clone() else {
            out.push(r);
            continue;
        };
        match by_hash.get(&hash) {
            Some(&i) => {
                let kept = &mut out[i];
                kept.seeders = kept.seeders.max(r.seeders);
                kept.leechers = kept.leechers.max(r.leechers);
                kept.magnet = kept.magnet.take().or(r.magnet);
                kept.torrent_url = kept.torrent_url.take().or(r.torrent_url);
                kept.size_bytes = kept.size_bytes.or(r.size_bytes);
            }
            None => {
                by_hash.insert(hash, out.len());
                out.push(r);
            }
        }
    }
    out
}

/// Score, drop blocked results, sort best first (ties: more seeders, newer).
pub fn rank(results: Vec<SearchResult>, profile: &Profile) -> Vec<SearchResult> {
    let mut out: Vec<SearchResult> = results
        .into_iter()
        .filter_map(|mut r| {
            r.score = scoring::score(&r, profile)?;
            Some(r)
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.seeders.cmp(&a.seeders))
            .then(b.published.cmp(&a.published))
    });
    out
}

pub(crate) fn magnet_from_hash(hash: &str, name: &str, trackers: &[&str]) -> String {
    let mut m = format!("magnet:?xt=urn:btih:{hash}&dn={}", urlencoding::encode(name));
    for t in trackers {
        m.push_str("&tr=");
        m.push_str(&urlencoding::encode(t));
    }
    m
}

/// Extract the hex info hash from a magnet link, if it has a v1 btih.
pub(crate) fn hash_from_magnet(magnet: &str) -> Option<String> {
    let start = magnet.find("urn:btih:")? + "urn:btih:".len();
    let hash: String = magnet[start..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    (hash.len() == 40).then(|| hash.to_ascii_lowercase())
}
