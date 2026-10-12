//! Torrent sources. Each indexer has a pure `parse_*` function (tested on
//! fixtures) and a thin fetch wrapper that goes through [`Http`].

pub mod animetosho;
pub mod nyaa;
pub mod public;
pub mod torznab;

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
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
    Yts,
    Apibay,
    Knaben,
    BitSearch,
    TorrentsCsv,
    Torznab,
}

impl IndexerId {
    /// Built-in sources (everything except user-configured Torznab).
    pub const BUILTIN: [IndexerId; 7] = [
        IndexerId::Nyaa,
        IndexerId::AnimeTosho,
        IndexerId::Yts,
        IndexerId::Apibay,
        IndexerId::Knaben,
        IndexerId::BitSearch,
        IndexerId::TorrentsCsv,
    ];

    pub fn default_name(self) -> &'static str {
        match self {
            IndexerId::Nyaa => "nyaa",
            IndexerId::AnimeTosho => "animetosho",
            IndexerId::Yts => "yts",
            IndexerId::Apibay => "piratebay",
            IndexerId::Knaben => "knaben",
            IndexerId::BitSearch => "bitsearch",
            IndexerId::TorrentsCsv => "torrents-csv",
            IndexerId::Torznab => "torznab",
        }
    }

    /// Which scopes a built-in source is searched for. Anime trackers stay out
    /// of movie/TV searches; movie-only YTS stays out of anime/TV.
    pub fn serves(self, scope: Scope) -> bool {
        use IndexerId::*;
        match (self, scope) {
            (_, Scope::All) => true,
            (Nyaa | AnimeTosho, s) => s == Scope::Anime,
            (Yts, s) => s == Scope::Movies,
            (Knaben, _) => true,
            (Apibay | BitSearch | TorrentsCsv, s) => s != Scope::Anime,
            (Torznab, _) => true,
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
    /// The release name says it ships without subtitles (see [`likely_no_subs`]).
    pub no_subs: bool,
}

impl SearchResult {
    pub fn new(indexer: IndexerId, title: String) -> Self {
        let release = parser::parse(&title);
        let no_subs = likely_no_subs(indexer, &title);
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
            no_subs,
        }
    }
}

static YTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(yts|yify)\b").unwrap());
// "RAW", or groups that only post raws ("Erai-raws" subs everything, despite the name).
static RAW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\braw\b|\b(ohys|leopard|snow)-raws\b").unwrap());
static SUB_HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(subs?|subbed|subtitled?|multi-?subs?|msubs?|esubs?|hc|hardsub(bed)?|legendad[oa]|vostfr)\b").unwrap()
});

/// Only the clear cases: YTS/YIFY encodes never include subtitles, and RAW
/// anime releases are untranslated. Most names say nothing either way, so
/// no flag doesn't mean subtitles are there.
pub fn likely_no_subs(indexer: IndexerId, title: &str) -> bool {
    if SUB_HINT.is_match(title) {
        return false;
    }
    indexer == IndexerId::Yts || YTS.is_match(title) || RAW.is_match(title)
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

/// Which sources a search uses: built-ins minus the disabled ones, plus Torznab.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    pub disabled: &'a [IndexerId],
    pub torznab: &'a [TorznabIndexer],
}

impl Sources<'_> {
    /// Every built-in on, no Torznab.
    pub const BUILTIN: Sources<'static> = Sources { disabled: &[], torznab: &[] };
}

/// Query every relevant indexer concurrently; one failing source doesn't
/// fail the search.
pub async fn search(http: &Http, query: &str, profile: &Profile, scope: Scope, sources: Sources<'_>) -> SearchResponse {
    type Fetch<'a> = futures::future::BoxFuture<'a, (String, anyhow::Result<Vec<SearchResult>>)>;
    let mut fetches: Vec<Fetch> = Vec::new();
    for id in IndexerId::BUILTIN {
        if !id.serves(scope) || sources.disabled.contains(&id) {
            continue;
        }
        let name = id.default_name().to_string();
        fetches.push(Box::pin(async move {
            let r = match id {
                IndexerId::Nyaa => nyaa::search(http, query).await,
                IndexerId::AnimeTosho => animetosho::search(http, query).await,
                IndexerId::Yts => public::yts(http, query).await,
                IndexerId::Apibay => public::apibay(http, query, scope).await,
                IndexerId::Knaben => public::knaben(http, query, scope).await,
                IndexerId::BitSearch => public::bitsearch(http, query).await,
                IndexerId::TorrentsCsv => public::torrents_csv(http, query).await,
                IndexerId::Torznab => unreachable!("not a built-in"),
            };
            (name, r)
        }));
    }
    for ix in sources.torznab.iter().filter(|i| i.enabled) {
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
                // Same torrent, same files: any site's name that tells is enough.
                kept.no_subs |= r.no_subs;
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
