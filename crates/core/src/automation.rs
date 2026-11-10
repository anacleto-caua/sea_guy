//! Auto-grab for followed shows: decide which search results are new
//! episodes of the show worth downloading. Pure functions; the fetching
//! and downloading live in `Core::check_followed`.
//!
//! Deliberately strict: a missed episode can be grabbed by hand, a wrong
//! automatic download is just noise.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use crate::indexers::SearchResult;
use crate::metadata::{normalize, similarity, strip_season_words, MediaKind, MATCH_THRESHOLD};
use crate::parser::{Episodes, Release};
use crate::scoring::Profile;

/// Minimum title similarity for an automatic grab (manual matching uses 0.7).
pub const GRAB_SIMILARITY: f64 = 0.85;

#[derive(Debug, Clone, PartialEq)]
pub struct FollowTarget {
    pub media_id: i64,
    pub titles: Vec<String>,
    pub total_episodes: Option<u32>,
    /// AniList status FINISHED: whole-season batches are acceptable.
    pub finished: bool,
}

impl FollowTarget {
    /// The season this AniList entry represents ("... 2nd Season" → 2).
    pub fn season(&self) -> u32 {
        self.titles.iter().find_map(|t| title_season(t)).unwrap_or(1)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FollowReport {
    pub media_id: i64,
    pub title: String,
    /// Release names started this run.
    pub grabbed: Vec<String>,
    pub error: Option<String>,
}

/// Outcome of "Find & download" on a Watch later entry.
#[derive(Debug, Clone, Default, Serialize)]
pub struct LaterReport {
    /// Release names started.
    pub grabbed: Vec<String>,
    /// Close results that weren't safe to start automatically.
    pub candidates: Vec<SearchResult>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Grab {
    pub result: SearchResult,
    pub episodes: Vec<u32>,
}

/// "Show 2nd Season" / "Show Season 2" / "Show S2" → Some(2).
pub fn title_season(title: &str) -> Option<u32> {
    let t = normalize(title);
    let w: Vec<&str> = t.split(' ').collect();
    let num = |s: &str| s.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<u32>().ok();
    for (i, word) in w.iter().enumerate() {
        let next = w.get(i + 1).copied().unwrap_or("");
        if *word == "season" {
            if let Some(n) = num(next) {
                return Some(n);
            }
        }
        if next == "season" {
            if let Some(n) = num(word).filter(|_| word.ends_with(['t', 'd', 'h'])) {
                return Some(n);
            }
        }
        if let Some(rest) = word.strip_prefix('s') {
            if !rest.is_empty() && rest.len() <= 2 && rest.chars().all(|c| c.is_ascii_digit()) {
                return rest.parse().ok();
            }
        }
    }
    None
}

/// Best similarity of a release title to any of the entry's titles.
fn title_similarity(titles: &[String], rel_title: &str) -> f64 {
    if rel_title.is_empty() {
        return 0.0;
    }
    titles
        .iter()
        .map(|title| similarity(rel_title, title).max(similarity(rel_title, &strip_season_words(title))))
        .fold(0.0, f64::max)
}

/// Is this release the followed show (right title, right season)?
pub fn release_matches(t: &FollowTarget, rel: &Release) -> bool {
    title_similarity(&t.titles, &rel.title) >= GRAB_SIMILARITY && rel.season.unwrap_or(1) == t.season()
}

/// Statuses (AniList, TMDB, Cinemeta) that mean no more episodes are coming.
pub fn is_finished(status: Option<&str>) -> bool {
    status.is_some_and(|s| ["finished", "ended", "canceled", "cancelled"].contains(&s.to_ascii_lowercase().as_str()))
}

/// Is this release the movie? Movie titles differ by a letter ("Alien" vs
/// "Aliens"), so the normalized title must equal one of the entry's; when
/// the entry has a year the release must carry one within a year of it.
/// No episode or season markers.
pub fn movie_matches(titles: &[String], year: Option<u32>, rel: &Release) -> bool {
    let year_ok = match year {
        Some(y) => rel.year.is_some_and(|r| r.abs_diff(y) <= 1),
        None => true,
    };
    let name = normalize(&rel.title);
    !name.is_empty()
        && titles.iter().any(|t| normalize(t) == name)
        && year_ok
        && rel.episodes.is_none()
        && rel.season.is_none()
        && !rel.batch
}

/// The best-ranked release of the movie with enough seeders.
/// `results` must already be ranked by the profile.
pub fn pick_movie(titles: &[String], year: Option<u32>, results: &[SearchResult], profile: &Profile) -> Option<Grab> {
    results
        .iter()
        .find(|r| r.seeders.unwrap_or(0) >= profile.min_seeders && movie_matches(titles, year, &r.release))
        .map(|r| Grab { result: r.clone(), episodes: Vec::new() })
}

/// Is this release the title picked in Search? Looser than the auto-grab
/// checks since a person picks from the list: the manual-match title bar,
/// for a movie no episode markers and a year within one (when both have
/// one), and for a per-season entry (AniList) the right season.
pub fn release_fits(titles: &[String], kind: MediaKind, per_season: bool, year: Option<u32>, rel: &Release) -> bool {
    if title_similarity(titles, &rel.title) < MATCH_THRESHOLD {
        return false;
    }
    if kind == MediaKind::Movie {
        let year_ok = match (year, rel.year) {
            (Some(y), Some(r)) => r.abs_diff(y) <= 1,
            _ => true,
        };
        return year_ok && rel.episodes.is_none() && rel.season.is_none();
    }
    let season = titles.iter().find_map(|t| title_season(t)).unwrap_or(1);
    !per_season || rel.season.unwrap_or(1) == season
}

/// Results that look like the entry by the manual-match title bar, for
/// choosing by hand when nothing was safe to start automatically.
pub fn near_misses(titles: &[String], results: &[SearchResult], limit: usize) -> Vec<SearchResult> {
    results
        .iter()
        .filter(|r| title_similarity(titles, &r.release.title) >= MATCH_THRESHOLD)
        .take(limit)
        .cloned()
        .collect()
}

/// Pick at most one release per missing episode, best-ranked first.
/// `results` must already be ranked by the profile (see `indexers::rank`).
pub fn pick_grabs(t: &FollowTarget, results: &[SearchResult], have: &HashSet<u32>, profile: &Profile) -> Vec<Grab> {
    let in_range = |n: u32| n >= 1 && t.total_episodes.is_none_or(|total| n <= total);
    let mut chosen: BTreeMap<u32, Grab> = BTreeMap::new();
    let mut covered: HashSet<u32> = have.clone();

    // A finished show with nothing on disk: one complete batch beats N singles.
    if t.finished && have.is_empty() {
        if let Some(total) = t.total_episodes {
            let batch = results.iter().find(|r| {
                release_matches(t, &r.release)
                    && r.seeders.unwrap_or(0) >= profile.min_seeders
                    && match r.release.episodes {
                        Some(Episodes::Range(a, b)) => a <= 1 && b >= total,
                        None => r.release.batch,
                        _ => false,
                    }
            });
            if let Some(b) = batch {
                return vec![Grab { result: b.clone(), episodes: (1..=total).collect() }];
            }
        }
    }

    for r in results {
        if r.seeders.unwrap_or(0) < profile.min_seeders || !release_matches(t, &r.release) {
            continue;
        }
        let Some(Episodes::Single(n)) = r.release.episodes else { continue };
        if !in_range(n) || covered.contains(&n) {
            continue;
        }
        covered.insert(n);
        chosen.insert(n, Grab { result: r.clone(), episodes: vec![n] });
    }
    chosen.into_values().collect()
}
