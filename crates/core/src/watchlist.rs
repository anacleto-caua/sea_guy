//! "Watch later": releases saved from Search without downloading them. Each
//! one is attached to a library entry (matched like an import would be), so
//! it shows up in the Library and can be downloaded or followed from there.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::indexers::Scope;
use crate::library::{self, Matcher};
use crate::metadata::{MatchQuery, MATCH_THRESHOLD};
use crate::parser;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct SavedRelease {
    pub id: i64,
    pub media_id: Option<i64>,
    pub title: String,
    pub link: String,
    pub size_bytes: Option<i64>,
    pub seeders: Option<i64>,
    pub indexer_name: String,
    pub saved_at: String,
}

/// The parts of a search result worth keeping.
#[derive(Debug, Clone, Deserialize)]
pub struct SaveRequest {
    pub title: String,
    pub magnet: Option<String>,
    pub torrent_url: Option<String>,
    pub size_bytes: Option<u64>,
    pub seeders: Option<u32>,
    #[serde(default)]
    pub indexer_name: String,
}

/// What a release name looks like to the matcher.
pub fn match_query(release_name: &str, scope: Scope) -> MatchQuery {
    let rel = parser::parse(release_name);
    let single_feature = rel.episodes.is_none() && rel.season.is_none() && !rel.batch;
    MatchQuery {
        title: rel.title,
        year: rel.year,
        season: rel.season,
        movie_like: scope == Scope::Movies || (scope != Scope::Anime && single_feature && rel.year.is_some()),
    }
}

/// Save a release for later. Returns the library entry it was filed under.
pub async fn save(db: &SqlitePool, r: &SaveRequest, scope: Scope, matcher: &impl Matcher) -> Result<i64> {
    link_of(r)?;
    let q = match_query(&r.title, scope);
    let found = matcher.find(&q).await?.filter(|(_, s)| *s >= MATCH_THRESHOLD).map(|(m, _)| m);
    let media_id = match found {
        Some(meta) => library::upsert_meta(db, &meta, None).await?,
        None => {
            // Unmatched: reuse an earlier unmatched entry with the same title.
            let existing: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM media WHERE path IS NULL AND anilist_id IS NULL AND tmdb_id IS NULL
                 AND imdb_id IS NULL AND title = ? COLLATE NOCASE",
            )
            .bind(&q.title)
            .fetch_optional(db)
            .await?;
            match existing {
                Some(id) => id,
                None => library::insert_unmatched(db, &q, None).await?,
            }
        }
    };
    attach(db, media_id, r).await?;
    Ok(media_id)
}

/// Save a release under an entry that's already known.
pub async fn attach(db: &SqlitePool, media_id: i64, r: &SaveRequest) -> Result<()> {
    let link = link_of(r)?;
    sqlx::query("UPDATE media SET watchlist = 1 WHERE id = ?").bind(media_id).execute(db).await?;
    sqlx::query(
        "INSERT INTO saved_releases (media_id, title, link, size_bytes, seeders, indexer_name) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(link) DO UPDATE SET media_id = excluded.media_id, seeders = excluded.seeders",
    )
    .bind(media_id)
    .bind(&r.title)
    .bind(link)
    .bind(r.size_bytes.map(|s| s as i64))
    .bind(r.seeders.map(i64::from))
    .bind(&r.indexer_name)
    .execute(db)
    .await?;
    Ok(())
}

fn link_of(r: &SaveRequest) -> Result<&str> {
    r.magnet
        .as_deref()
        .or(r.torrent_url.as_deref())
        .ok_or_else(|| anyhow::anyhow!("this result has no magnet or torrent link"))
}

pub async fn saved_for(db: &SqlitePool, media_id: i64) -> Result<Vec<SavedRelease>> {
    Ok(sqlx::query_as(
        "SELECT id, media_id, title, link, size_bytes, seeders, indexer_name, saved_at
         FROM saved_releases WHERE media_id = ? ORDER BY saved_at DESC, id DESC",
    )
    .bind(media_id)
    .fetch_all(db)
    .await?)
}

pub async fn get(db: &SqlitePool, id: i64) -> Result<SavedRelease> {
    sqlx::query_as(
        "SELECT id, media_id, title, link, size_bytes, seeders, indexer_name, saved_at FROM saved_releases WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| anyhow::anyhow!("saved release not found"))
}

pub async fn remove(db: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM saved_releases WHERE id = ?").bind(id).execute(db).await?;
    Ok(())
}

/// Take an entry off the Watch later list (its saved releases go too). The
/// entry itself stays; with nothing else keeping it listed it's hidden
/// from the Library (see [`library::LISTED`]).
pub async fn unlist(db: &SqlitePool, media_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM saved_releases WHERE media_id = ?").bind(media_id).execute(db).await?;
    sqlx::query("UPDATE media SET watchlist = 0 WHERE id = ?").bind(media_id).execute(db).await?;
    Ok(())
}

/// After an episode is marked watched: a Watch later entry that's now fully
/// watched leaves the list. A movie counts once watched; a show only when
/// every announced episode is, so one with an unknown count stays put.
/// Returns whether it was taken off.
pub async fn unlist_if_watched(db: &SqlitePool, episode_id: i64) -> Result<bool> {
    let row: Option<(i64, String, Option<i64>, bool)> = sqlx::query_as(
        "SELECT m.id, m.kind, m.total_episodes, m.watchlist FROM episodes e JOIN media m ON m.id = e.media_id WHERE e.id = ?",
    )
    .bind(episode_id)
    .fetch_optional(db)
    .await?;
    let Some((media_id, kind, total, true)) = row else { return Ok(false) };
    let watched: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM episodes WHERE media_id = ? AND season IS NOT 0 AND watched = 1")
            .bind(media_id)
            .fetch_one(db)
            .await?;
    let done = if kind == "movie" { watched > 0 } else { total.is_some_and(|t| t > 0 && watched >= t) };
    if done {
        unlist(db, media_id).await?;
    }
    Ok(done)
}

/// Put an existing library entry on the list (no release attached).
pub async fn list_media(db: &SqlitePool, media_id: i64) -> Result<()> {
    sqlx::query("UPDATE media SET watchlist = 1 WHERE id = ?").bind(media_id).execute(db).await?;
    Ok(())
}
