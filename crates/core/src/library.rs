//! The library: index existing folders in place (never moves user files),
//! match them to AniList/TMDB, and import finished downloads into
//! `<library>/Anime|Movies/<Title (Year)>/` via hardlinks (copy fallback),
//! so torrents keep seeding from `Downloads/` untouched.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;
use sqlx::SqlitePool;

use crate::http::Http;
use crate::metadata::{self, anilist, cinemeta, tmdb, MatchQuery, MediaKind, MediaMeta, MetaSource, MATCH_THRESHOLD};
use crate::parser::{self, Episodes};
use crate::torrent::{DownloadInfo, DownloadState};

pub const VIDEO_EXTS: &[&str] = &["mkv", "mp4", "avi", "m4v", "webm", "mov", "wmv", "ts"];
/// Files next to a video that travel with it on import (same stem).
const SIDECAR_EXTS: &[&str] = &["ass", "ssa", "srt", "vtt", "sub", "idx", "mka"];
/// Top-level folders whose children are the actual shows.
const CONTAINER_DIRS: &[&str] = &["anime", "movies", "series", "tv"];
const SKIP_DIRS: &[&str] = &["downloads"];
/// Subfolders holding extras, not episodes.
const EXTRA_DIRS: &[&str] = &[
    "bonus", "extra", "extras", "special", "specials", "sp", "nc", "ncop", "nced", "creditless", "featurettes",
    "menu", "menus", "scans", "fonts", "attachments", "ost", "cd", "cds", "sample", "samples",
];

// ---------------------------------------------------------------- matching

#[allow(async_fn_in_trait)]
pub trait Matcher {
    /// Best candidate with its score; callers compare against [`MATCH_THRESHOLD`].
    async fn find(&self, q: &MatchQuery) -> Result<Option<(MediaMeta, f64)>>;
}

/// AniList first (anime, including anime films); then TMDB when a key is set,
/// else Cinemeta (no key) for movies and live-action series.
pub struct OnlineMatcher<'a> {
    pub http: &'a Http,
    pub tmdb_key: Option<String>,
}

impl Matcher for OnlineMatcher<'_> {
    async fn find(&self, q: &MatchQuery) -> Result<Option<(MediaMeta, f64)>> {
        if q.title.trim().is_empty() {
            return Ok(None);
        }
        let mut candidates = Vec::new();
        if let Some(n) = q.season.filter(|s| *s > 1) {
            candidates.extend(anilist::search(self.http, &metadata::season_query(&q.title, n)).await?);
        }
        candidates.extend(anilist::search(self.http, &q.title).await?);
        let mut best = metadata::best_match(q, &candidates);

        if best.as_ref().is_none_or(|(_, s)| *s < MATCH_THRESHOLD) {
            let kind = if q.movie_like { MediaKind::Movie } else { MediaKind::Series };
            let found = match &self.tmdb_key {
                Some(key) => tmdb::search(self.http, key, kind, &q.title, q.year).await?,
                None => cinemeta::search(self.http, kind, &q.title).await?,
            };
            if let Some(t) = metadata::best_match(q, &found) {
                if best.as_ref().is_none_or(|(_, s)| t.1 > *s) {
                    best = Some(t);
                }
            }
        }
        // Cinemeta search results have no description; fetch the full entry.
        if let Some((m, score)) = &best {
            if m.source == MetaSource::Imdb && *score >= MATCH_THRESHOLD {
                if let Ok(full) = cinemeta::by_id(self.http, m.kind, m.id).await {
                    best = Some((full, *score));
                }
            }
        }
        Ok(best)
    }
}

// ---------------------------------------------------------------- discovery

/// One show/movie on disk: a folder (or a loose file) and its main video files.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub root: PathBuf,
    pub files: Vec<PathBuf>,
}

pub fn discover(library: &Path) -> Vec<Group> {
    let mut out = Vec::new();
    for entry in read_dir_sorted(library) {
        let name = file_name_lower(&entry);
        if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        if entry.is_dir() && CONTAINER_DIRS.contains(&name.as_str()) {
            for child in read_dir_sorted(&entry) {
                out.extend(group_of(&child));
            }
        } else {
            out.extend(group_of(&entry));
        }
    }
    out
}

fn group_of(path: &Path) -> Option<Group> {
    if path.is_file() {
        return is_video(path).then(|| Group { root: path.to_path_buf(), files: vec![path.to_path_buf()] });
    }
    let files = collect_videos(path);
    (!files.is_empty()).then(|| Group { root: path.to_path_buf(), files })
}

/// Video files under `dir`, skipping extras folders. Sorted.
pub fn collect_videos(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in read_dir_sorted(&d) {
            let name = file_name_lower(&e);
            if name.starts_with('.') {
                continue;
            }
            if e.is_dir() {
                if !EXTRA_DIRS.contains(&name.as_str()) {
                    stack.push(e);
                }
            } else if is_video(&e) && !name.contains("sample") {
                out.push(e);
            }
        }
    }
    out.sort();
    out
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn file_name_lower(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_video(p: &Path) -> bool {
    p.extension()
        .map(|e| VIDEO_EXTS.iter().any(|v| e.eq_ignore_ascii_case(v)))
        .unwrap_or(false)
}

// ---------------------------------------------------------------- analysis

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeFile {
    pub path: PathBuf,
    pub season: u32,
    pub number: u32,
}

/// A file that isn't a numbered episode (recap, OVA, bonus...): kept as an extra.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraFile {
    pub path: PathBuf,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub query: MatchQuery,
    pub episodes: Vec<EpisodeFile>,
    pub extras: Vec<ExtraFile>,
}

/// Work out title/year/season from the folder chain and episode numbers from files.
pub fn analyze(g: &Group) -> Analysis {
    let root_name = if g.root.is_file() {
        g.root.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        g.root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    };
    let root = parser::parse(&root_name);

    // Intermediate folders between root and files often carry year/season
    // ("Chobits/Chobits [1080p;H265] (2002)/...").
    let mut middle = Vec::new();
    for f in &g.files {
        let mut p = f.parent();
        while let Some(dir) = p {
            if dir == g.root || !dir.starts_with(&g.root) {
                break;
            }
            if let Some(n) = dir.file_name() {
                middle.push(parser::parse(&n.to_string_lossy()));
            }
            p = dir.parent();
        }
    }
    let files: Vec<(PathBuf, parser::Release)> = g
        .files
        .iter()
        .map(|f| (f.clone(), parser::parse(&f.file_name().unwrap_or_default().to_string_lossy())))
        .collect();

    let first_file_title = files.first().map(|(_, r)| r.title.clone()).unwrap_or_default();
    let title = if root.title.is_empty() { first_file_title } else { root.title.clone() };
    let year = root
        .year
        .or_else(|| middle.iter().find_map(|r| r.year))
        .or_else(|| files.iter().find_map(|(_, r)| r.year));
    let season = root
        .season
        .or_else(|| middle.iter().find_map(|r| r.season))
        .or_else(|| files.iter().find_map(|(_, r)| r.season));

    let mut episodes: Vec<EpisodeFile> = files
        .iter()
        .filter_map(|(p, r)| match r.episodes {
            Some(Episodes::Single(n)) => Some(EpisodeFile {
                path: p.clone(),
                season: r.season.or(season).unwrap_or(1),
                number: n,
            }),
            _ => None,
        })
        .collect();

    let numbered = !episodes.is_empty();
    let mut extras = Vec::new();
    if numbered {
        // Numbered episodes plus unnumbered files: those are specials/recaps/bonus.
        extras = files
            .iter()
            .filter(|(_, r)| !matches!(r.episodes, Some(Episodes::Single(_))))
            .map(|(p, r)| ExtraFile { path: p.clone(), label: extra_label(&r.title, &title, p) })
            .collect();
    } else {
        // No numbers anywhere: a single feature, or episodes in sort order.
        episodes = files
            .iter()
            .enumerate()
            .map(|(i, (p, _))| EpisodeFile { path: p.clone(), season: season.unwrap_or(1), number: i as u32 + 1 })
            .collect();
    }
    let movie_like = files.len() == 1 && !numbered && season.is_none();

    Analysis { query: MatchQuery { title, year, season, movie_like }, episodes, extras }
}

/// "Chobits - Bonus - Recap 8.5" in show "Chobits" → "Bonus - Recap 8.5".
pub fn extra_label(file_title: &str, show: &str, path: &Path) -> String {
    let t = file_title.trim();
    let rest = match t.get(..show.len()) {
        Some(head) if !show.is_empty() && head.eq_ignore_ascii_case(show) => &t[show.len()..],
        _ => t,
    };
    let rest = rest.trim_start_matches(|c: char| c == '-' || c == '_' || c == '.' || c.is_whitespace()).trim();
    if rest.is_empty() {
        path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    } else {
        rest.to_string()
    }
}

// ---------------------------------------------------------------- persistence

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanReport {
    pub groups: usize,
    pub matched: usize,
    pub unmatched: usize,
    pub episodes: usize,
    pub errors: Vec<String>,
}

/// Index every folder and (re)try matching the unmatched ones.
pub async fn scan(db: &SqlitePool, library: &Path, matcher: &impl Matcher) -> Result<ScanReport> {
    scan_inner(db, library, matcher, true).await
}

/// Background variant: only new folders are looked up online; known
/// unmatched ones wait for a manual scan or "Fix match".
pub async fn scan_quiet(db: &SqlitePool, library: &Path, matcher: &impl Matcher) -> Result<ScanReport> {
    scan_inner(db, library, matcher, false).await
}

async fn scan_inner(db: &SqlitePool, library: &Path, matcher: &impl Matcher, retry_unmatched: bool) -> Result<ScanReport> {
    let mut report = ScanReport::default();
    for g in discover(library) {
        report.groups += 1;
        let a = analyze(&g);
        let path = g.root.to_string_lossy().into_owned();

        let existing: Option<(i64, bool, bool)> = sqlx::query_as(
            "SELECT id, manual_match, (anilist_id IS NOT NULL OR tmdb_id IS NOT NULL) FROM media WHERE path = ?",
        )
        .bind(&path)
        .fetch_optional(db)
        .await?;

        let media_id = match existing {
            Some((id, manual, matched)) if manual || matched || !retry_unmatched => Some(id),
            other => {
                let found = match matcher.find(&a.query).await {
                    Ok(f) => f.filter(|(_, s)| *s >= MATCH_THRESHOLD).map(|(m, _)| m),
                    Err(e) => {
                        report.errors.push(format!("{}: {e:#}", a.query.title));
                        None
                    }
                };
                match (found, other) {
                    (Some(meta), Some((id, _, _))) => Some(assign_meta(db, id, &meta, false).await?),
                    (Some(meta), None) => Some(upsert_meta(db, &meta, Some(&path)).await?),
                    (None, Some((id, _, _))) => Some(id),
                    (None, None) => Some(insert_unmatched(db, &a.query, Some(&path)).await?),
                }
            }
        };
        let Some(media_id) = media_id else { continue };

        let (matched, kind, total): (bool, String, Option<i64>) =
            sqlx::query_as(&format!("SELECT {MATCHED}, kind, total_episodes FROM media WHERE id = ?"))
                .bind(media_id)
                .fetch_one(db)
                .await?;
        if matched {
            report.matched += 1;
        } else {
            report.unmatched += 1;
        }
        // One unnumbered file for a multi-episode show is a compilation or
        // movie cut, not "episode 1 of 6".
        if a.query.movie_like && kind != "movie" && total.is_some_and(|t| t > 1) {
            upsert_extra(db, media_id, &a.episodes[0].path, "Full feature (single file)").await?;
            report.episodes += 1;
        } else {
            for e in &a.episodes {
                upsert_episode(db, media_id, e.season, e.number, &e.path).await?;
                report.episodes += 1;
            }
        }
        for x in &a.extras {
            upsert_extra(db, media_id, &x.path, &x.label).await?;
            report.episodes += 1;
        }
    }
    forget_missing_files(db).await?;
    Ok(report)
}

/// SQL for "has metadata from any source".
const MATCHED: &str = "(anilist_id IS NOT NULL OR tmdb_id IS NOT NULL OR imdb_id IS NOT NULL)";

async fn upsert_episode(db: &SqlitePool, media_id: i64, season: u32, number: u32, path: &Path) -> Result<()> {
    release_path_elsewhere(db, media_id, path, Some((season, number))).await?;
    sqlx::query(
        "INSERT INTO episodes (media_id, season, number, file_path) VALUES (?, ?, ?, ?)
         ON CONFLICT(media_id, season, number) DO UPDATE SET file_path = excluded.file_path",
    )
    .bind(media_id)
    .bind(season)
    .bind(number)
    .bind(path.to_string_lossy().as_ref())
    .execute(db)
    .await?;
    Ok(())
}

/// Specials/extras are season 0, numbered in the order they were found;
/// a file already known keeps its row.
async fn upsert_extra(db: &SqlitePool, media_id: i64, path: &Path, label: &str) -> Result<()> {
    let p = path.to_string_lossy();
    let existing: Option<i64> =
        sqlx::query_scalar("SELECT id FROM episodes WHERE media_id = ? AND season = 0 AND file_path = ?")
            .bind(media_id)
            .bind(p.as_ref())
            .fetch_optional(db)
            .await?;
    if let Some(id) = existing {
        sqlx::query("UPDATE episodes SET label = ? WHERE id = ?").bind(label).bind(id).execute(db).await?;
        return Ok(());
    }
    release_path_elsewhere(db, media_id, path, None).await?;
    sqlx::query(
        "INSERT INTO episodes (media_id, season, number, file_path, label)
         VALUES (?, 0, (SELECT COALESCE(MAX(number), 0) + 1 FROM episodes WHERE media_id = ? AND season = 0), ?, ?)",
    )
    .bind(media_id)
    .bind(media_id)
    .bind(p.as_ref())
    .bind(label)
    .execute(db)
    .await?;
    Ok(())
}

/// A file moving to another slot (e.g. "episode 1" → extra) leaves no stale
/// duplicate: untouched rows go, rows with watch history just lose the path.
async fn release_path_elsewhere(db: &SqlitePool, media_id: i64, path: &Path, keep: Option<(u32, u32)>) -> Result<()> {
    let (ks, kn) = keep.map(|(s, n)| (i64::from(s), i64::from(n))).unwrap_or((-1, -1));
    let p = path.to_string_lossy();
    sqlx::query(
        "DELETE FROM episodes WHERE media_id = ? AND file_path = ? AND NOT (season = ? AND number = ?)
         AND watched = 0 AND position_s = 0",
    )
    .bind(media_id)
    .bind(p.as_ref())
    .bind(ks)
    .bind(kn)
    .execute(db)
    .await?;
    sqlx::query("UPDATE episodes SET file_path = NULL WHERE media_id = ? AND file_path = ? AND NOT (season = ? AND number = ?)")
        .bind(media_id)
        .bind(p.as_ref())
        .bind(ks)
        .bind(kn)
        .execute(db)
        .await?;
    Ok(())
}

/// Episodes whose file vanished keep their watch progress but lose the path.
async fn forget_missing_files(db: &SqlitePool) -> Result<()> {
    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT id, file_path FROM episodes WHERE file_path IS NOT NULL")
        .fetch_all(db)
        .await?;
    for (id, p) in rows {
        if !Path::new(&p).exists() {
            sqlx::query("UPDATE episodes SET file_path = NULL WHERE id = ?").bind(id).execute(db).await?;
        }
    }
    Ok(())
}

pub(crate) async fn insert_unmatched(db: &SqlitePool, q: &MatchQuery, path: Option<&str>) -> Result<i64> {
    let kind = if q.movie_like { "movie" } else { "anime" };
    let id = sqlx::query("INSERT INTO media (kind, title, year, path) VALUES (?, ?, ?, ?)")
        .bind(kind)
        .bind(&q.title)
        .bind(q.year)
        .bind(path)
        .execute(db)
        .await?
        .last_insert_rowid();
    Ok(id)
}

fn id_column(source: MetaSource) -> &'static str {
    match source {
        MetaSource::Anilist => "anilist_id",
        MetaSource::Tmdb => "tmdb_id",
        MetaSource::Imdb => "imdb_id",
    }
}

async fn write_fields(db: &SqlitePool, id: i64, m: &MediaMeta, manual: bool) -> Result<()> {
    let sql = format!(
        "UPDATE media SET {col} = ?, kind = ?, title = ?, year = ?, cover_url = ?, banner_url = ?, description = ?,
         format = ?, status = ?, total_episodes = ?, alt_titles = ?, manual_match = MAX(manual_match, ?) WHERE id = ?",
        col = id_column(m.source)
    );
    sqlx::query(&sql)
        .bind(m.id)
        .bind(m.kind.as_str())
        .bind(&m.title)
        .bind(m.year)
        .bind(&m.cover_url)
        .bind(&m.banner_url)
        .bind(&m.description)
        .bind(&m.format)
        .bind(&m.status)
        .bind(m.episodes)
        .bind(serde_json::to_string(&m.alt_titles)?)
        .bind(manual)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// The row already holding this metadata, if any.
pub async fn find_meta(db: &SqlitePool, m: &MediaMeta) -> Result<Option<i64>> {
    let sql = format!("SELECT id FROM media WHERE {} = ?", id_column(m.source));
    Ok(sqlx::query_scalar(&sql).bind(m.id).fetch_optional(db).await?)
}

/// Find-or-create the row for this metadata; sets `path` if the row has none.
pub async fn upsert_meta(db: &SqlitePool, m: &MediaMeta, path: Option<&str>) -> Result<i64> {
    let sql = format!("SELECT id FROM media WHERE {} = ?", id_column(m.source));
    let found: Option<i64> = sqlx::query_scalar(&sql).bind(m.id).fetch_optional(db).await?;
    let id = match found {
        Some(id) => {
            if let Some(p) = path {
                sqlx::query("UPDATE OR IGNORE media SET path = COALESCE(path, ?) WHERE id = ?")
                    .bind(p)
                    .bind(id)
                    .execute(db)
                    .await?;
            }
            id
        }
        None => sqlx::query("INSERT INTO media (kind, title, path) VALUES (?, ?, ?)")
            .bind(m.kind.as_str())
            .bind(&m.title)
            .bind(path)
            .execute(db)
            .await?
            .last_insert_rowid(),
    };
    write_fields(db, id, m, false).await?;
    Ok(id)
}

/// Point an existing row at `m`. If another row already has that metadata,
/// the two are merged (episodes and path move over) and the merged id returned.
pub async fn assign_meta(db: &SqlitePool, media_id: i64, m: &MediaMeta, manual: bool) -> Result<i64> {
    let sql = format!("SELECT id FROM media WHERE {} = ? AND id != ?", id_column(m.source));
    let other: Option<i64> = sqlx::query_scalar(&sql).bind(m.id).bind(media_id).fetch_optional(db).await?;
    let Some(target) = other else {
        // Clear the other sources' ids so a TMDB→AniList fix doesn't keep both.
        sqlx::query("UPDATE media SET anilist_id = NULL, tmdb_id = NULL, imdb_id = NULL WHERE id = ?")
            .bind(media_id)
            .execute(db)
            .await?;
        write_fields(db, media_id, m, manual).await?;
        return Ok(media_id);
    };

    let mut tx = db.begin().await?;
    // Episodes both rows have: keep the watch history (and a file) of either
    // before the leftover duplicates go with the merged row.
    sqlx::query(
        "UPDATE episodes AS t SET watched = MAX(t.watched, o.watched), position_s = MAX(t.position_s, o.position_s),
                file_path = COALESCE(t.file_path, o.file_path)
         FROM episodes AS o
         WHERE t.media_id = ? AND o.media_id = ? AND o.season IS t.season AND o.number = t.number AND t.season IS NOT 0",
    )
    .bind(target)
    .bind(media_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE OR IGNORE episodes SET media_id = ? WHERE media_id = ?")
        .bind(target)
        .bind(media_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE OR IGNORE grabs SET media_id = ? WHERE media_id = ?")
        .bind(target)
        .bind(media_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE downloads SET media_id = ? WHERE media_id = ?")
        .bind(target)
        .bind(media_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE saved_releases SET media_id = ? WHERE media_id = ?")
        .bind(target)
        .bind(media_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE media SET watchlist = MAX(watchlist, (SELECT watchlist FROM media WHERE id = ?)) WHERE id = ?")
        .bind(media_id)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    let path: Option<String> = sqlx::query_scalar("SELECT path FROM media WHERE id = ?")
        .bind(media_id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM media WHERE id = ?").bind(media_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE media SET path = COALESCE(path, ?) WHERE id = ?")
        .bind(path)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    write_fields(db, target, m, manual).await?;
    Ok(target)
}

// ---------------------------------------------------------------- queries

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MediaSummary {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub year: Option<i64>,
    pub cover_url: Option<String>,
    pub format: Option<String>,
    pub total_episodes: Option<i64>,
    /// Regular episodes with a file on disk.
    pub available: i64,
    pub watched: i64,
    /// Episodes' worth watched: finished ones count 1, started ones their fraction.
    pub progress: f64,
    /// Specials/recaps/bonus files on disk.
    pub extras: i64,
    /// Same as `watched`/`progress`, for extras: a show whose only file is a
    /// single-file compilation tracks its progress there.
    pub extras_watched: i64,
    pub extras_progress: f64,
    pub matched: bool,
    pub followed: bool,
    /// Saved from Search for later.
    pub watchlist: bool,
    pub saved_releases: i64,
    /// Files without subtitles in the preferred languages (set by Core).
    #[sqlx(default)]
    pub missing_subs: i64,
}

/// Which entries the Library shows. Entries are never deleted (their watch
/// history is kept); one with no files, no live download, not followed and
/// not on Watch later is just hidden until something brings it back.
pub const LISTED: &str = "(m.followed = 1 OR m.watchlist = 1
    OR EXISTS (SELECT 1 FROM episodes x WHERE x.media_id = m.id AND x.file_path IS NOT NULL)
    OR EXISTS (SELECT 1 FROM downloads d WHERE d.media_id = m.id AND d.state != 'removed' AND d.imported_at IS NULL))";

/// Whether the Library shows this entry (see [`LISTED`]).
pub async fn is_listed(db: &SqlitePool, media_id: i64) -> Result<bool> {
    Ok(sqlx::query_scalar(&format!("SELECT {LISTED} FROM media m WHERE m.id = ?"))
        .bind(media_id)
        .fetch_optional(db)
        .await?
        .unwrap_or(false))
}

pub async fn list(db: &SqlitePool) -> Result<Vec<MediaSummary>> {
    Ok(sqlx::query_as(&format!(
        "SELECT m.id, m.kind, m.title, m.year, m.cover_url, m.format, m.total_episodes,
                COUNT(CASE WHEN e.season IS NOT 0 THEN e.file_path END) AS available,
                COALESCE(SUM(CASE WHEN e.season IS NOT 0 THEN e.watched END), 0) AS watched,
                COALESCE(SUM(CASE WHEN e.season IS NOT 0 THEN
                    CASE WHEN e.watched THEN 1.0
                         WHEN e.duration_s > 0 THEN MIN(e.position_s / e.duration_s, 1.0)
                         ELSE 0.0 END END), 0.0) AS progress,
                COUNT(CASE WHEN e.season = 0 THEN e.file_path END) AS extras,
                COALESCE(SUM(CASE WHEN e.season = 0 AND e.file_path IS NOT NULL THEN e.watched END), 0) AS extras_watched,
                COALESCE(SUM(CASE WHEN e.season = 0 AND e.file_path IS NOT NULL THEN
                    CASE WHEN e.watched THEN 1.0
                         WHEN e.duration_s > 0 THEN MIN(e.position_s / e.duration_s, 1.0)
                         ELSE 0.0 END END), 0.0) AS extras_progress,
                (m.anilist_id IS NOT NULL OR m.tmdb_id IS NOT NULL OR m.imdb_id IS NOT NULL) AS matched,
                m.followed, m.watchlist,
                (SELECT COUNT(*) FROM saved_releases r WHERE r.media_id = m.id) AS saved_releases
         FROM media m LEFT JOIN episodes e ON e.media_id = m.id
         WHERE {LISTED}
         GROUP BY m.id
         ORDER BY m.title COLLATE NOCASE"
    ))
    .fetch_all(db)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct EpisodeRow {
    pub id: i64,
    pub season: Option<i64>,
    pub number: i64,
    pub file_path: Option<String>,
    pub position_s: f64,
    pub watched: bool,
    /// Extras (season 0): what the file is, e.g. "Bonus - Recap 8.5".
    pub label: Option<String>,
    /// Subtitle languages found ("eng,eng:signs"); None until checked.
    pub subs: Option<String>,
    pub audio: Option<String>,
    /// Automatic subtitle download: "ok", or why it didn't happen.
    pub subs_fetch: Option<String>,
    /// No subtitles in the preferred languages (set by Core).
    #[sqlx(default)]
    pub missing_subs: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaDetail {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub alt_titles: Vec<String>,
    pub year: Option<i64>,
    pub format: Option<String>,
    pub status: Option<String>,
    pub total_episodes: Option<i64>,
    pub cover_url: Option<String>,
    pub banner_url: Option<String>,
    pub description: Option<String>,
    pub path: Option<String>,
    pub anilist_id: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<i64>,
    pub manual_match: bool,
    pub audio_langs: Option<String>,
    pub sub_langs: Option<String>,
    pub followed: bool,
    pub watchlist: bool,
    pub last_checked: Option<String>,
    pub episodes: Vec<EpisodeRow>,
    pub saved: Vec<crate::watchlist::SavedRelease>,
}

#[derive(sqlx::FromRow)]
struct MediaRow {
    id: i64,
    kind: String,
    title: String,
    alt_titles: String,
    year: Option<i64>,
    format: Option<String>,
    status: Option<String>,
    total_episodes: Option<i64>,
    cover_url: Option<String>,
    banner_url: Option<String>,
    description: Option<String>,
    path: Option<String>,
    anilist_id: Option<i64>,
    tmdb_id: Option<i64>,
    imdb_id: Option<i64>,
    manual_match: bool,
    audio_langs: Option<String>,
    sub_langs: Option<String>,
    followed: bool,
    watchlist: bool,
    last_checked: Option<String>,
}

pub async fn get(db: &SqlitePool, id: i64) -> Result<MediaDetail> {
    let m: MediaRow = sqlx::query_as(
        "SELECT id, kind, title, alt_titles, year, format, status, total_episodes, cover_url, banner_url,
                description, path, anilist_id, tmdb_id, imdb_id, manual_match, audio_langs, sub_langs, followed,
                watchlist, last_checked
         FROM media WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .context("no such media")?;
    let episodes = sqlx::query_as(
        "SELECT id, season, number, file_path, position_s, watched, label,
                CASE WHEN subs_for IS file_path THEN subs END AS subs, audio, subs_fetch
         FROM episodes WHERE media_id = ? ORDER BY season = 0, season, number",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    Ok(MediaDetail {
        id: m.id,
        kind: m.kind,
        title: m.title,
        alt_titles: serde_json::from_str(&m.alt_titles).unwrap_or_default(),
        year: m.year,
        format: m.format,
        status: m.status,
        total_episodes: m.total_episodes,
        cover_url: m.cover_url,
        banner_url: m.banner_url,
        description: m.description,
        path: m.path,
        anilist_id: m.anilist_id,
        tmdb_id: m.tmdb_id,
        imdb_id: m.imdb_id,
        manual_match: m.manual_match,
        audio_langs: m.audio_langs,
        sub_langs: m.sub_langs,
        followed: m.followed,
        watchlist: m.watchlist,
        last_checked: m.last_checked,
        episodes,
        saved: crate::watchlist::saved_for(db, id).await?,
    })
}

// ---------------------------------------------------------------- import

#[derive(Debug, Clone, Serialize)]
pub struct ImportResult {
    pub info_hash: String,
    pub media_id: Option<i64>,
    pub files: usize,
    pub error: Option<String>,
}

/// Import every finished download that hasn't been imported yet.
pub async fn import_finished(
    db: &SqlitePool,
    library: &Path,
    downloads: &[DownloadInfo],
    matcher: &impl Matcher,
) -> Result<Vec<ImportResult>> {
    let mut out = Vec::new();
    for d in downloads {
        let finished = d.state == DownloadState::Seeding || (d.state == DownloadState::Paused && d.progress >= 1.0);
        if !finished {
            continue;
        }
        let row: Option<(i64, String, Option<i64>)> = sqlx::query_as(
            "SELECT id, release_name, media_id FROM downloads WHERE info_hash = ? AND imported_at IS NULL AND import_error IS NULL",
        )
        .bind(&d.info_hash)
        .fetch_optional(db)
        .await?;
        let Some((row_id, release_name, known_media)) = row else { continue };

        let result = import_one(db, library, d, &release_name, known_media, matcher).await;
        let (media_id, files, error) = match result {
            Ok((m, n)) => (Some(m), n, None),
            Err(e) => (None, 0, Some(format!("{e:#}"))),
        };
        sqlx::query("UPDATE downloads SET imported_at = CASE WHEN ? IS NULL THEN datetime('now') END, import_error = ?, media_id = ? WHERE id = ?")
            .bind(&error)
            .bind(&error)
            .bind(media_id)
            .bind(row_id)
            .execute(db)
            .await?;
        out.push(ImportResult { info_hash: d.info_hash.clone(), media_id, files, error });
    }
    Ok(out)
}

async fn import_one(
    db: &SqlitePool,
    library: &Path,
    d: &DownloadInfo,
    release_name: &str,
    known_media: Option<i64>,
    matcher: &impl Matcher,
) -> Result<(i64, usize)> {
    let src = PathBuf::from(&d.content_path);
    let files = if src.is_file() {
        vec![src.clone()]
    } else if src.is_dir() {
        collect_videos(&src)
    } else {
        anyhow::bail!("downloaded files not found at {}", src.display());
    };
    anyhow::ensure!(!files.is_empty(), "no video files in download");

    let rel = parser::parse(release_name);
    let q = MatchQuery {
        title: rel.title.clone(),
        year: rel.year,
        season: rel.season,
        movie_like: files.len() == 1 && rel.episodes.is_none() && rel.season.is_none(),
    };
    // Downloads started from a followed show already know their media.
    type KnownMedia = (i64, String, Option<u32>, String, Option<String>);
    let known: Option<KnownMedia> = match known_media {
        Some(id) => sqlx::query_as("SELECT id, title, year, kind, path FROM media WHERE id = ?")
            .bind(id)
            .fetch_optional(db)
            .await?,
        None => None,
    };
    let meta = match known {
        Some(_) => None,
        None => matcher.find(&q).await?.filter(|(_, s)| *s >= MATCH_THRESHOLD).map(|(m, _)| m),
    };

    let (title, year, kind) = match (&known, &meta) {
        (Some((_, t, y, k, _)), _) => (
            t.clone(),
            *y,
            match k.as_str() {
                "movie" => MediaKind::Movie,
                "series" => MediaKind::Series,
                _ => MediaKind::Anime,
            },
        ),
        (None, Some(m)) => (m.title.clone(), m.year, m.kind),
        (None, None) => (q.title.clone(), q.year, if q.movie_like { MediaKind::Movie } else { MediaKind::Anime }),
    };
    // A movie torrent with several videos (extras, alternate cuts): the biggest is the film.
    let files = if kind == MediaKind::Movie && files.len() > 1 {
        files.into_iter().max_by_key(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0)).into_iter().collect()
    } else {
        files
    };
    let folder = match year {
        Some(y) => format!("{} ({y})", safe_name(&title)),
        None => safe_name(&title),
    };
    // A show that already has a folder (from a scan) keeps getting episodes there.
    let existing_dir = known.as_ref().and_then(|k| k.4.clone()).map(PathBuf::from).filter(|p| p.is_dir());
    let base = existing_dir
        .unwrap_or_else(|| library.join(kind_folder(kind)).join(&folder));
    let base_str = base.to_string_lossy().into_owned();

    let media_id = match (&known, &meta) {
        (Some((id, ..)), _) => {
            sqlx::query("UPDATE OR IGNORE media SET path = COALESCE(path, ?) WHERE id = ?")
                .bind(&base_str)
                .bind(id)
                .execute(db)
                .await?;
            *id
        }
        (None, Some(m)) => upsert_meta(db, m, Some(&base_str)).await?,
        (None, None) => {
            let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM media WHERE path = ?")
                .bind(&base_str)
                .fetch_optional(db)
                .await?;
            match existing {
                Some(id) => id,
                None => insert_unmatched(db, &q, Some(&base_str)).await?,
            }
        }
    };

    let mut count = 0;
    for f in &files {
        let fr = parser::parse(&f.file_name().unwrap_or_default().to_string_lossy());
        let number = match (fr.episodes, rel.episodes) {
            (Some(Episodes::Single(n)), _) => Some(n),
            (None, Some(Episodes::Single(n))) if files.len() == 1 => Some(n),
            _ if kind == MediaKind::Movie && files.len() == 1 => Some(1),
            _ => None,
        };
        let season = fr.season.or(rel.season).unwrap_or(1);
        let ext = f.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "mkv".into());
        let group = fr.group.or(rel.group.clone()).map(|g| format!(" [{}]", safe_name(&g))).unwrap_or_default();

        let (dir, stem) = match (kind, number) {
            (MediaKind::Movie, _) => (base.clone(), folder.clone()),
            (_, Some(n)) => (
                base.join(format!("Season {season:02}")),
                format!("{} - S{season:02}E{n:02}{group}", safe_name(&title)),
            ),
            (_, None) => (base.join("Specials"), f.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
        };
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let dst = dir.join(format!("{stem}.{ext}"));
        link_or_copy(f, &dst)?;
        link_sidecars(f, &dir, &stem)?;
        match number {
            Some(n) => upsert_episode(db, media_id, season, n, &dst).await?,
            None => upsert_extra(db, media_id, &dst, &extra_label(&fr.title, &title, f)).await?,
        }
        count += 1;
    }
    Ok((media_id, count))
}

fn kind_folder(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie => "Movies",
        MediaKind::Series => "TV",
        MediaKind::Anime => "Anime",
    }
}

/// Hardlink so the torrent keeps seeding the original; copy across volumes.
fn link_or_copy(src: &Path, dst: &Path) -> Result<()> {
    if dst.exists() {
        return Ok(());
    }
    if std::fs::hard_link(src, dst).is_err() {
        std::fs::copy(src, dst).with_context(|| format!("copying {} to {}", src.display(), dst.display()))?;
    }
    Ok(())
}

/// `Show - 01.ass`, `Show - 01.eng.srt`, `Show - 01.mka` next to the video.
fn link_sidecars(video: &Path, dst_dir: &Path, dst_stem: &str) -> Result<()> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else { return Ok(()) };
    let stem = stem.to_string_lossy();
    for e in read_dir_sorted(dir) {
        let name = e.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let ext_ok = e.extension().is_some_and(|x| SIDECAR_EXTS.iter().any(|s| x.eq_ignore_ascii_case(s)));
        if ext_ok && name.starts_with(stem.as_ref()) && e.is_file() {
            let rest = &name[stem.len()..];
            link_or_copy(&e, &dst_dir.join(format!("{dst_stem}{rest}")))?;
        }
    }
    Ok(())
}

/// Library files an import made from a download's files: hardlinks of them,
/// or (cross-volume imports) same-size copies with the same extension. Only
/// `videos` and their same-stem sidecars are candidates, so files the user
/// put there themselves are never picked.
pub fn imported_copies(content: &Path, videos: &[PathBuf]) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    let mut stack = vec![content.to_path_buf()];
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            stack.extend(read_dir_sorted(&p));
        } else if let Ok(m) = std::fs::metadata(&p) {
            sources.push((p, m.len()));
        }
    }
    let ext = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_lowercase());
    let from_download = |f: &Path| {
        let Ok(len) = std::fs::metadata(f).map(|m| m.len()) else { return false };
        sources.iter().any(|(src, src_len)| {
            same_file::is_same_file(src, f).unwrap_or(false) || (*src_len == len && ext(src) == ext(f))
        })
    };
    let mut out: Vec<PathBuf> = Vec::new();
    for v in videos {
        // Sidecars only count next to a video that came from the download.
        if !v.is_file() || !from_download(v) {
            continue;
        }
        for f in std::iter::once(v.clone()).chain(sidecars(v)) {
            if !out.contains(&f) && f.is_file() && from_download(&f) {
                out.push(f);
            }
        }
    }
    out
}

/// Subtitle/audio files next to `video` that belong to it: its stem, then a
/// dot (`Show - 01.eng.srt`), so `Show - 010.ass` never counts for `Show - 01`.
pub fn sidecars(video: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else { return Vec::new() };
    let stem = stem.to_string_lossy();
    read_dir_sorted(dir)
        .into_iter()
        .filter(|e| {
            let name = e.file_name().unwrap_or_default().to_string_lossy().into_owned();
            name.strip_prefix(stem.as_ref()).is_some_and(|rest| rest.starts_with('.'))
                && e.extension().is_some_and(|x| SIDECAR_EXTS.iter().any(|s| x.eq_ignore_ascii_case(s)))
                && e.is_file()
        })
        .collect()
}

/// After deleting `file`, remove the folders it leaves empty, up to (not
/// including) `root`. Non-empty folders stop the walk.
pub fn remove_empty_parents(file: &Path, root: &Path) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d == root || !d.starts_with(root) || std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// Make a title safe as a folder/file name on Windows and Linux.
pub fn safe_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = joined.trim_end_matches(['.', ' ']);
    let mut out: String = trimmed.chars().take(120).collect();
    if out.is_empty() {
        out = "Untitled".into();
    }
    out
}
