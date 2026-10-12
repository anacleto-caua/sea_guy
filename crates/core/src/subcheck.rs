//! Which library files lack usable subtitles, and fetching those from
//! OpenSubtitles. Languages are read once per file (see [`crate::probe`]),
//! when it's new or changed; the "missing" verdict uses the current
//! preferences, so a change in Settings applies right away.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::Serialize;
use sqlx::SqlitePool;

use crate::http::Http;
use crate::{probe, subs, Settings};

/// Preferred languages: the show's own list if set, else Settings'.
pub fn pref_langs(own: Option<&str>, global: &[String]) -> Vec<String> {
    match own.filter(|o| !o.trim().is_empty()) {
        Some(o) => o.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect(),
        None => global.to_vec(),
    }
}

/// Read languages of files not checked yet (or changed since); `only`
/// limits it to one episode. Returns how many were read.
pub async fn check(db: &SqlitePool, only: Option<i64>) -> Result<usize> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, file_path FROM episodes
         WHERE file_path IS NOT NULL AND subs_for IS NOT file_path AND (? IS NULL OR id = ?)",
    )
    .bind(only)
    .bind(only)
    .fetch_all(db)
    .await?;
    for (id, path) in &rows {
        let p = PathBuf::from(path);
        let langs = tokio::task::spawn_blocking(move || probe::file_langs(&p)).await?;
        let (subs, audio) = match langs {
            Ok(l) => (Some(l.subs_csv()), Some(l.audio_csv())),
            Err(e) => {
                // Unknown, not "none": never flagged or fetched.
                tracing::debug!("can't read tracks of {path}: {e:#}");
                (None, None)
            }
        };
        sqlx::query("UPDATE episodes SET subs = ?, audio = ?, subs_for = ?, subs_fetch = NULL WHERE id = ?")
            .bind(subs)
            .bind(audio)
            .bind(path)
            .bind(id)
            .execute(db)
            .await?;
    }
    Ok(rows.len())
}

/// Read everything again on the next check (a manual "Scan library").
pub async fn recheck_all(db: &SqlitePool) -> Result<()> {
    sqlx::query("UPDATE episodes SET subs_for = NULL").execute(db).await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Candidate {
    id: i64,
    media_id: i64,
    file_path: String,
    season: Option<i64>,
    number: i64,
    subs: String,
    audio: Option<String>,
    title: String,
    kind: String,
    imdb_id: Option<i64>,
    sub_langs: Option<String>,
}

/// Checked files whose subtitles are missing.
async fn missing(db: &SqlitePool, s: &Settings, media: Option<i64>, untried_only: bool) -> Result<Vec<(Candidate, Vec<String>)>> {
    let rows: Vec<Candidate> = sqlx::query_as(
        "SELECT e.id, e.media_id, e.file_path, e.season, e.number, e.subs, e.audio, m.title, m.kind, m.imdb_id, m.sub_langs
         FROM episodes e JOIN media m ON m.id = e.media_id
         WHERE e.file_path IS NOT NULL AND e.subs_for IS e.file_path AND e.subs IS NOT NULL
           AND (? IS NULL OR e.media_id = ?) AND (? = 0 OR e.subs_fetch IS NULL)
         ORDER BY m.id, e.season = 0, e.season, e.number",
    )
    .bind(media)
    .bind(media)
    .bind(untried_only)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|c| {
            let prefs = pref_langs(c.sub_langs.as_deref(), &s.sub_langs);
            probe::subs_missing(&c.subs, c.audio.as_deref().unwrap_or(""), &prefs).then_some((c, prefs))
        })
        .collect())
}

/// Episodes missing subtitles, per library entry (for the Library badges).
pub async fn missing_counts(db: &SqlitePool, s: &Settings) -> Result<HashMap<i64, i64>> {
    let mut out = HashMap::new();
    for (c, _) in missing(db, s, None, false).await? {
        *out.entry(c.media_id).or_insert(0) += 1;
    }
    Ok(out)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FetchReport {
    pub fetched: usize,
    /// "E3: no subtitle made for this exact file", ...
    pub failed: Vec<String>,
}

/// After the service pushes back (rate limit, quota, rejected key, outage)
/// background fetching waits until this time. In memory only: a restart
/// tries once more, then waits again.
static PAUSED_UNTIL: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

/// Background fetching only looks at files from the last 30 days: searching
/// a whole library automatically is what gets an IP banned. Older files have
/// the "Fetch subtitles" button.
const AUTO_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);

fn paused() -> bool {
    PAUSED_UNTIL.lock().unwrap().is_some_and(|t| Instant::now() < t)
}

fn pause(d: Duration) {
    *PAUSED_UNTIL.lock().unwrap() = Some(Instant::now() + d);
}

fn until(reset: Option<chrono::DateTime<chrono::Utc>>) -> Duration {
    reset
        .and_then(|r| (r - chrono::Utc::now()).to_std().ok())
        .map_or(Duration::from_secs(24 * 3600), |d| d + Duration::from_secs(60))
}

/// Errors that mean "stop asking for a while", and for how long. Anything
/// else is about one file and is stored on it.
pub fn pushback(e: &anyhow::Error) -> Option<Duration> {
    if let Some(q) = e.chain().find_map(|c| c.downcast_ref::<subs::QuotaExceeded>()) {
        return Some(until(q.reset));
    }
    if let Some(s) = e.chain().find_map(|c| c.downcast_ref::<crate::http::StatusError>()) {
        return match s.status.as_u16() {
            429 => Some(Duration::from_secs(3600)),
            // Bad key or User-Agent: retrying won't help until Settings change.
            401 | 403 | 406 => Some(Duration::from_secs(24 * 3600)),
            500..=599 => Some(Duration::from_secs(1800)),
            _ => None,
        };
    }
    // Network trouble (DNS, timeouts): try again later, not on every tick.
    e.chain().any(|c| c.is::<reqwest::Error>()).then_some(Duration::from_secs(1800))
}

fn recent(path: &str) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < AUTO_MAX_AGE))
}

/// Download a subtitle for each episode missing one, at most `limit`.
/// `manual` (the button) includes older files and ones an earlier attempt
/// gave up on; the background run skips everything while paused. Both stop
/// at the first push back from the service. Only safe picks are taken (see
/// [`subs::pick_auto`]); the rest are left for the manual search, with the
/// reason stored.
pub async fn fetch_missing(
    db: &SqlitePool,
    http: &Http,
    s: &Settings,
    media: Option<i64>,
    manual: bool,
    limit: usize,
) -> Result<FetchReport> {
    let key = s
        .opensubtitles_api_key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("set an OpenSubtitles API key in Settings (free at opensubtitles.com/consumers)"))?;
    let mut report = FetchReport::default();
    if !manual && paused() {
        return Ok(report);
    }
    let todo = missing(db, s, media, !manual).await?.into_iter().filter(|(c, _)| manual || recent(&c.file_path));
    for (c, prefs) in todo.take(limit) {
        let label = if c.kind == "movie" { c.title.clone() } else { format!("{} E{}", c.title, c.number) };
        match fetch_one(http, &key, &c, &prefs).await {
            Ok(Some(left)) => {
                report.fetched += 1;
                // Read the new file in; that also clears subs_fetch.
                sqlx::query("UPDATE episodes SET subs_for = NULL WHERE id = ?").bind(c.id).execute(db).await?;
                check(db, Some(c.id)).await?;
                sqlx::query("UPDATE episodes SET subs_fetch = 'ok' WHERE id = ?").bind(c.id).execute(db).await?;
                if let Some((0, reset)) = left {
                    pause(until(reset));
                    report.failed.push(subs::QuotaExceeded { reset }.to_string());
                    break;
                }
            }
            Ok(None) => {
                let why = "no subtitle made for this exact file was found";
                report.failed.push(format!("{label}: {why}"));
                sqlx::query("UPDATE episodes SET subs_fetch = ? WHERE id = ?").bind(why).bind(c.id).execute(db).await?;
            }
            Err(e) => {
                if let Some(wait) = pushback(&e) {
                    // Not this file's fault: it stays untried for later.
                    pause(wait);
                    report.failed.push(format!("{e:#}; paused for {} min", wait.as_secs() / 60));
                    tracing::warn!("OpenSubtitles pushed back, pausing {wait:?}: {e:#}");
                    break;
                }
                report.failed.push(format!("{label}: {e:#}"));
                sqlx::query("UPDATE episodes SET subs_fetch = ? WHERE id = ?").bind(format!("{e:#}")).bind(c.id).execute(db).await?;
            }
        }
    }
    Ok(report)
}

/// Downloads left and their reset time, when the service said.
type Left = Option<(i64, Option<chrono::DateTime<chrono::Utc>>)>;

async fn fetch_one(http: &Http, key: &str, c: &Candidate, prefs: &[String]) -> Result<Option<Left>> {
    let movie = c.kind == "movie";
    let extra = c.season == Some(0);
    let video = PathBuf::from(&c.file_path);
    let hash = {
        let v = video.clone();
        tokio::task::spawn_blocking(move || subs::moviehash(&v).ok()).await?
    };
    // An IMDb id pins the title. Episode numbering only lines up with IMDb's
    // outside anime (AniList splits seasons differently), and never for extras.
    let precise = c.imdb_id.is_some() && !extra && (movie || c.kind != "anime");
    let q = subs::SubQuery {
        title: c.title.clone(),
        season: if movie || extra { None } else { c.season.and_then(|s| u32::try_from(s).ok()) },
        episode: if movie || extra { None } else { u32::try_from(c.number).ok() },
        moviehash: hash,
        langs: prefs.to_vec(),
        imdb_id: if precise { c.imdb_id } else { None },
    };
    let hits = subs::search(http, key, &q).await?;
    let Some(hit) = subs::pick_auto(&hits, prefs, precise) else { return Ok(None) };
    let got = subs::download(http, key, hit.file_id).await?;
    let dst = subs::sub_path(&video, &hit.language, "srt");
    std::fs::write(&dst, &got.bytes)?;
    tracing::info!("subtitles for {}: {}", c.file_path, dst.display());
    Ok(Some(got.remaining.map(|r| (r.max(0), got.reset))))
}
