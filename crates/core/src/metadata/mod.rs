//! Title metadata: AniList for anime (no key needed), TMDB for movies/series
//! when a key is set, Cinemeta (IMDb ids, no key) otherwise.
//! Separate from indexers on purpose, so a blocked torrent site never
//! breaks browsing the library.

pub mod anilist;
pub mod cinemeta;
pub mod tmdb;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetaSource {
    Anilist,
    Tmdb,
    /// Cinemeta; ids are IMDb numbers without the "tt".
    Imdb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Anime,
    Series,
    Movie,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Anime => "anime",
            MediaKind::Series => "series",
            MediaKind::Movie => "movie",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaMeta {
    pub source: MetaSource,
    pub id: i64,
    pub kind: MediaKind,
    pub title: String,
    pub alt_titles: Vec<String>,
    pub year: Option<u32>,
    pub format: Option<String>,
    pub status: Option<String>,
    pub episodes: Option<u32>,
    pub cover_url: Option<String>,
    pub banner_url: Option<String>,
    pub description: Option<String>,
}

impl MediaMeta {
    pub fn all_titles(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.title.as_str()).chain(self.alt_titles.iter().map(String::as_str))
    }
}

/// What we know about a folder or release before looking it up.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatchQuery {
    pub title: String,
    pub year: Option<u32>,
    pub season: Option<u32>,
    /// True when it looks like a single feature file rather than episodes.
    pub movie_like: bool,
}

/// Minimum score for an automatic match.
pub const MATCH_THRESHOLD: f64 = 0.7;

/// Best candidate and its score (0..~1.2), if any candidate exists.
pub fn best_match(q: &MatchQuery, candidates: &[MediaMeta]) -> Option<(MediaMeta, f64)> {
    candidates
        .iter()
        .map(|c| (c, score(q, c)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, s)| (c.clone(), s))
}

pub fn score(q: &MatchQuery, c: &MediaMeta) -> f64 {
    let sequel = q.season.is_some_and(|s| s > 1);
    let mut s = c
        .all_titles()
        .map(|t| {
            let base = similarity(&q.title, t);
            // "Show 2nd Season" should match "Show" + season 2 as well as "Show" does.
            if sequel { base.max(similarity(&q.title, &strip_season_words(t))) } else { base }
        })
        .fold(0.0, f64::max);

    if let (Some(a), Some(b)) = (q.year, c.year) {
        s += match a.abs_diff(b) {
            0 | 1 => 0.1,
            _ => -0.15,
        };
    }
    if let Some(season) = q.season.filter(|s| *s > 1) {
        let has = c.all_titles().any(|t| mentions_season(t, season));
        s += if has { 0.15 } else { -0.1 };
    }
    if q.movie_like != (c.kind == MediaKind::Movie) {
        s -= 0.05;
    }
    s
}

/// Sørensen–Dice on character bigrams of normalized titles; 1.0 on exact match.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (normalize(a), normalize(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let bigrams = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.chars().filter(|c| *c != ' ').collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (x, mut y) = (bigrams(&a), bigrams(&b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    let total = x.len() + y.len();
    let mut hits = 0;
    for g in &x {
        if let Some(i) = y.iter().position(|h| h == g) {
            y.swap_remove(i);
            hits += 1;
        }
    }
    2.0 * hits as f64 / total as f64
}

pub fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(fold_accent)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// "Malèna" and "Malena" are the same title.
fn fold_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' => 'u',
        'ý' | 'ÿ' => 'y',
        'š' | 'ś' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        'ł' => 'l',
        'ř' => 'r',
        c => c,
    }
}

fn mentions_season(title: &str, n: u32) -> bool {
    let t = normalize(title);
    let ord = match n {
        2 => "2nd",
        3 => "3rd",
        _ => "",
    };
    let words: Vec<&str> = t.split(' ').collect();
    let num = n.to_string();
    let nth = format!("{n}th");
    words.iter().any(|w| *w == num || *w == nth || (!ord.is_empty() && *w == ord))
}

/// Drop "2nd Season", "Season 2", "Part 2", "S2" style words from a title.
pub fn strip_season_words(title: &str) -> String {
    let t = normalize(title);
    let words: Vec<&str> = t.split(' ').collect();
    let is_marker = |w: &str| matches!(w, "season" | "part" | "cour");
    let is_num = |w: &str| {
        let digits = w.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        let next = words.get(i + 1).copied().unwrap_or("");
        if is_marker(w) && is_num(next) {
            i += 2; // "season 2"
        } else if is_num(w) && is_marker(next) {
            i += 2; // "2nd season"
        } else if w.len() <= 3 && w.starts_with('s') && w[1..].chars().all(|c| c.is_ascii_digit()) && w.len() > 1 {
            i += 1; // "s2"
        } else {
            out.push(w);
            i += 1;
        }
    }
    out.join(" ")
}

/// "2nd Season" style suffix AniList uses for sequels.
pub fn season_query(title: &str, n: u32) -> String {
    let suffix = match n {
        2 => "2nd".to_string(),
        3 => "3rd".to_string(),
        _ => format!("{n}th"),
    };
    format!("{title} {suffix} Season")
}

/// Strip simple HTML (AniList descriptions contain <br>, <i>, ...).
pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&quot;", "\"").replace("&#039;", "'").trim().to_string()
}
