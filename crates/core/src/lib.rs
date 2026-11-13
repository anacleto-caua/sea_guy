//! sea_core: everything except the UI. No Tauri dependency so it can be reused
//! from the desktop shell, a future Android build, or a CLI.

pub mod automation;
pub mod db;
pub mod http;
pub mod indexers;
pub mod library;
pub mod metadata;
pub mod net;
pub mod parser;
pub mod paths;
pub mod player;
pub mod probe;
pub mod scoring;
pub mod settings;
pub mod subcheck;
pub mod subs;
pub mod sync;
pub mod torrent;
pub mod watchlist;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use library::{ImportResult, MediaDetail, MediaSummary, OnlineMatcher, ScanReport};
use metadata::{anilist, cinemeta, tmdb, MediaKind, MediaMeta, MetaSource};
pub use settings::Settings;
use serde::Serialize;
use torrent::{DownloadInfo, DownloadState, EngineConfig, TorrentEngine};

/// Owns every long-lived resource. When this is shut down, nothing of
/// sea_guy keeps running: this is the kill switch.
pub struct Core {
    pub db: SqlitePool,
    pub paths: paths::AppPaths,
    pub http: Arc<http::Http>,
    pub torrents: Arc<TorrentEngine>,
    pub player: Arc<player::Player>,
    /// Serializes scans and imports so they don't race on the same rows.
    library_lock: Arc<Mutex<()>>,
    /// Device sync, while it's switched on.
    devices: Mutex<Option<sync::DeviceSync>>,
    shutdown: CancellationToken,
}

impl Core {
    pub async fn start(paths: paths::AppPaths) -> Result<Self> {
        std::fs::create_dir_all(&paths.data_dir)?;
        let db = db::open(&paths.db_file()).await?;
        let shutdown = CancellationToken::new();
        let http = Arc::new(http::Http::new(db.clone(), shutdown.clone())?);
        let first_run = !Settings::exists(&db).await?;
        let mut settings = Settings::load(&db).await?;
        // Portable installs (and tests) keep the library next to their data.
        if first_run && paths.portable {
            settings.library_dir = paths.data_dir.join("media");
            settings.save(&db).await?;
        }
        // No home dir (Android) gives a relative default; anchor it in our data dir.
        if settings.library_dir.is_relative() {
            settings.library_dir = paths.data_dir.join(&settings.library_dir);
            settings.save(&db).await?;
        }
        let torrents = TorrentEngine::start(EngineConfig::from_settings(paths.torrent_state_dir(), &settings), shutdown.clone());
        let player = Arc::new(player::Player::new(paths.data_dir.join("ipc"), shutdown.clone()));
        let core = Self {
            db,
            paths,
            http,
            torrents,
            player,
            library_lock: Arc::new(Mutex::new(())),
            devices: Mutex::new(None),
            shutdown,
        };
        if settings.sync_devices {
            // Sync is a convenience: never let it keep the app from starting.
            if let Err(e) = core.restart_devices(&settings).await {
                tracing::warn!("device sync didn't start: {e:#}");
            }
        }
        core.spawn_importer();
        core.spawn_follower();
        core.spawn_stats();
        Ok(core)
    }

    /// While the app is open, check followed shows every `follow_interval_min`.
    fn spawn_follower(&self) {
        let (db, http, torrents, token) = (self.db.clone(), self.http.clone(), self.torrents.clone(), self.shutdown.clone());
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            let mut last: Option<std::time::Instant> = None;
            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tick.tick() => {}
                }
                let Ok(s) = Settings::load(&db).await else { continue };
                let every = Duration::from_secs(u64::from(s.follow_interval_min.max(5)) * 60);
                if s.follow_interval_min == 0 || last.is_some_and(|t| t.elapsed() < every) {
                    continue;
                }
                last = Some(std::time::Instant::now());
                match run_follow_checks(&db, &http, &torrents).await {
                    Ok(reports) => {
                        for r in reports.iter().filter(|r| !r.grabbed.is_empty() || r.error.is_some()) {
                            tracing::info!("follow {}: grabbed {:?} error {:?}", r.title, r.grabbed, r.error);
                        }
                    }
                    Err(e) => tracing::warn!("follow check failed: {e:#}"),
                }
            }
        });
    }

    /// Every 15s while the app is open, import finished downloads. The
    /// library folder is also rescanned at startup and every 10 minutes, so
    /// files added by hand show up without pressing "Scan".
    fn spawn_importer(&self) {
        let (db, http, torrents, lock, token) =
            (self.db.clone(), self.http.clone(), self.torrents.clone(), self.library_lock.clone(), self.shutdown.clone());
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(15));
            let mut last_scan: Option<std::time::Instant> = None;
            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tick.tick() => {}
                }
                let Ok(s) = Settings::load(&db).await else { continue };
                let matcher = OnlineMatcher { http: &http, tmdb_key: s.tmdb_api_key.clone() };
                let mut imported = false;
                if s.auto_import {
                    let downloads = torrents.list().await;
                    let _guard = lock.lock().await;
                    match library::import_finished(&db, &s.library_dir, &downloads, &matcher).await {
                        Ok(done) => {
                            for r in done {
                                imported = true;
                                tracing::info!("imported {}: {:?}", r.info_hash, r.error);
                            }
                        }
                        Err(e) => tracing::warn!("import failed: {e:#}"),
                    }
                }
                if imported || last_scan.is_none_or(|t| t.elapsed() >= Duration::from_secs(600)) {
                    last_scan = Some(std::time::Instant::now());
                    let _guard = lock.lock().await;
                    if let Err(e) = library::scan_quiet(&db, &s.library_dir, &matcher).await {
                        tracing::warn!("library rescan failed: {e:#}");
                    }
                }
                // New or changed files: read their subtitle tracks, then fetch
                // what's missing. A few per tick; failures aren't retried.
                if let Err(e) = subcheck::check(&db, None).await {
                    tracing::warn!("subtitle check failed: {e:#}");
                }
                let has_key = s.opensubtitles_api_key.as_deref().is_some_and(|k| !k.trim().is_empty());
                if s.auto_subs && has_key {
                    match subcheck::fetch_missing(&db, &http, &s, None, false, 3).await {
                        Ok(r) if !r.failed.is_empty() => tracing::info!("subtitles not fetched: {:?}", r.failed),
                        Ok(_) => {}
                        Err(e) => tracing::warn!("subtitle fetch failed: {e:#}"),
                    }
                }
            }
        });
    }

    /// librqbit's transfer counters reset whenever a torrent (re)starts, so
    /// lifetime totals are accumulated here. Finished torrents seed for as
    /// long as the app is open; nothing stops them at a ratio.
    fn spawn_stats(&self) {
        const EVERY: Duration = Duration::from_secs(5);
        let (db, torrents, token) = (self.db.clone(), self.torrents.clone(), self.shutdown.clone());
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(EVERY);
            let mut seen: std::collections::HashMap<String, (u64, u64)> = Default::default();
            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tick.tick() => {}
                }
                if torrents.take_reset().await {
                    tokio::spawn(readd_unfinished(db.clone(), torrents.clone(), token.clone()));
                }
                for d in torrents.list().await {
                    if d.state == DownloadState::Blocked {
                        continue; // last known numbers, not live ones
                    }
                    let (up0, down0) = seen.get(&d.info_hash).copied().unwrap_or((0, 0));
                    // A counter that went down means the torrent restarted from zero.
                    let up = if d.uploaded_bytes >= up0 { d.uploaded_bytes - up0 } else { d.uploaded_bytes };
                    let down = if d.fetched_bytes >= down0 { d.fetched_bytes - down0 } else { d.fetched_bytes };
                    seen.insert(d.info_hash.clone(), (d.uploaded_bytes, d.fetched_bytes));
                    let active = matches!(d.state, DownloadState::Downloading | DownloadState::Seeding);
                    let res = sqlx::query(
                        "UPDATE downloads SET uploaded_total = uploaded_total + ?, downloaded_total = downloaded_total + ?,
                         active_secs = active_secs + ? WHERE info_hash = ?",
                    )
                    .bind(up as i64)
                    .bind(down as i64)
                    .bind(if active { EVERY.as_secs() as i64 } else { 0 })
                    .bind(&d.info_hash)
                    .execute(&db)
                    .await;
                    if let Err(e) = res {
                        tracing::warn!("saving torrent stats: {e}");
                    }
                }
            }
        });
    }

    pub async fn scan_library(&self) -> Result<ScanReport> {
        let s = self.settings().await?;
        let _guard = self.library_lock.lock().await;
        let matcher = OnlineMatcher { http: &self.http, tmdb_key: s.tmdb_api_key.clone() };
        let report = library::scan(&self.db, &s.library_dir, &matcher).await?;
        // Also re-read every file's subtitle tracks (the importer does it).
        subcheck::recheck_all(&self.db).await?;
        Ok(report)
    }

    /// Torrents with their lifetime totals and import status.
    pub async fn downloads(&self) -> Result<Vec<DownloadView>> {
        type Row = (i64, i64, i64, Option<String>, Option<String>, Option<String>, Option<i64>);
        let mut out = Vec::new();
        for info in self.torrents.list().await {
            let row: Option<Row> = sqlx::query_as(
                "SELECT uploaded_total, downloaded_total, active_secs, added_at, imported_at, import_error, media_id
                 FROM downloads WHERE info_hash = ?",
            )
            .bind(&info.info_hash)
            .fetch_optional(&self.db)
            .await?;
            let (up, down, active, added_at, imported_at, import_error, media_id) = row.unwrap_or_default();
            let uploaded_total = (up as u64).max(info.uploaded_bytes);
            out.push(DownloadView {
                total_ratio: if info.total_bytes > 0 { uploaded_total as f64 / info.total_bytes as f64 } else { 0.0 },
                uploaded_total,
                downloaded_total: (down as u64).max(info.fetched_bytes),
                active_secs: active as u64,
                added_at,
                imported_at,
                import_error,
                media_id,
                info,
            });
        }
        Ok(out)
    }

    /// Remove a torrent (optionally with its files). It's marked removed so a
    /// reset engine doesn't bring it back.
    pub async fn remove_download(&self, info_hash: &str, delete_files: bool) -> Result<()> {
        self.torrents.remove(info_hash, delete_files).await?;
        mark_removed(&self.db, info_hash).await
    }

    /// Clear a failed import so the importer tries again.
    pub async fn retry_import(&self, info_hash: &str) -> Result<()> {
        sqlx::query("UPDATE downloads SET import_error = NULL, imported_at = NULL WHERE info_hash = ?")
            .bind(info_hash)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn import_now(&self) -> Result<Vec<ImportResult>> {
        let s = self.settings().await?;
        let downloads = self.torrents.list().await;
        let _guard = self.library_lock.lock().await;
        let matcher = OnlineMatcher { http: &self.http, tmdb_key: s.tmdb_api_key.clone() };
        library::import_finished(&self.db, &s.library_dir, &downloads, &matcher).await
    }

    pub async fn library(&self) -> Result<Vec<MediaSummary>> {
        let mut list = library::list(&self.db).await?;
        let missing = subcheck::missing_counts(&self.db, &self.settings().await?).await?;
        for m in &mut list {
            m.missing_subs = missing.get(&m.id).copied().unwrap_or(0);
        }
        Ok(list)
    }

    pub async fn media(&self, id: i64) -> Result<MediaDetail> {
        let mut m = library::get(&self.db, id).await?;
        let prefs = subcheck::pref_langs(m.sub_langs.as_deref(), &self.settings().await?.sub_langs);
        for e in &mut m.episodes {
            e.missing_subs = e.file_path.is_some()
                && e.subs.as_deref().is_some_and(|s| probe::subs_missing(s, e.audio.as_deref().unwrap_or(""), &prefs));
        }
        Ok(m)
    }

    /// Download subtitles now for a library entry's files that lack them,
    /// including ones an automatic attempt gave up on.
    pub async fn fetch_missing_subtitles(&self, media_id: i64) -> Result<subcheck::FetchReport> {
        subcheck::check(&self.db, None).await?;
        subcheck::fetch_missing(&self.db, &self.http, &self.settings().await?, Some(media_id), true, usize::MAX).await
    }

    /// Search metadata for the "fix match" dialog.
    pub async fn metadata_search(&self, source: MetaSource, kind: MediaKind, query: &str) -> Result<Vec<MediaMeta>> {
        match source {
            MetaSource::Anilist => anilist::search(&self.http, query).await,
            MetaSource::Tmdb => tmdb::search(&self.http, &self.tmdb_key().await?, kind, query, None).await,
            MetaSource::Imdb => cinemeta::search(&self.http, kind, query).await,
        }
    }

    /// User picked a match: fetch full metadata and pin it (rescans won't change it).
    pub async fn set_match(&self, media_id: i64, source: MetaSource, kind: MediaKind, id: i64) -> Result<MediaDetail> {
        let meta = match source {
            MetaSource::Anilist => anilist::by_id(&self.http, id).await?,
            MetaSource::Tmdb => tmdb::by_id(&self.http, &self.tmdb_key().await?, kind, id).await?,
            MetaSource::Imdb => cinemeta::by_id(&self.http, kind, id).await?,
        };
        let _guard = self.library_lock.lock().await;
        let id = library::assign_meta(&self.db, media_id, &meta, true).await?;
        library::get(&self.db, id).await
    }

    /// Play an episode in mpv with the show's (or global) language preferences,
    /// resuming where it was left. Progress is saved as it plays.
    pub async fn play_episode(&self, episode_id: i64) -> Result<()> {
        self.play_episode_with(episode_id, Vec::new()).await
    }

    pub async fn play_episode_with(&self, episode_id: i64, extra_args: Vec<String>) -> Result<()> {
        let s = self.settings().await?;
        let mpv = player::find_mpv(s.mpv_path.as_deref())
            .ok_or_else(|| anyhow::anyhow!("mpv not found; install it or set its path in Settings"))?;
        let (req, media_id) = self.play_request(episode_id, extra_args).await?;
        let rx = self.player.play(&mpv, req, Some(episode_id), Some(media_id)).await?;
        self.track_progress(episode_id, rx);
        Ok(())
    }

    /// What to play for an episode: file, resume point, label and languages
    /// (show override or Settings). Also used for players we don't control.
    pub async fn play_request(&self, episode_id: i64, extra_args: Vec<String>) -> Result<(player::PlayRequest, i64)> {
        type Row = (Option<String>, f64, bool, i64, Option<i64>, i64, String, String, Option<String>, Option<String>, Option<String>);
        let row: Option<Row> = sqlx::query_as(
            "SELECT e.file_path, e.position_s, e.watched, e.number, e.season, m.id, m.title, m.kind, m.audio_langs, m.sub_langs,
                    e.label
             FROM episodes e JOIN media m ON m.id = e.media_id WHERE e.id = ?",
        )
        .bind(episode_id)
        .fetch_optional(&self.db)
        .await?;
        let Some((file, pos, watched, number, season, media_id, title, kind, audio, subs, extra)) = row else {
            anyhow::bail!("no such episode");
        };
        let file = file.filter(|f| std::path::Path::new(f).exists()).ok_or_else(|| anyhow::anyhow!("file is missing on disk"))?;

        let s = self.settings().await?;
        let langs = |own: Option<String>, global: &[String]| -> Vec<String> {
            match own.filter(|o| !o.trim().is_empty()) {
                Some(o) => o.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect(),
                None => global.to_vec(),
            }
        };
        let label = match (kind.as_str(), season) {
            ("movie", _) => title.clone(),
            (_, Some(0)) => format!("{title} - {}", extra.as_deref().unwrap_or("Special")),
            (_, Some(s)) if s > 1 => format!("{title} - S{s}E{number:02}"),
            _ => format!("{title} - {number:02}"),
        };
        let req = player::PlayRequest {
            target: file,
            title: label,
            // A finished episode starts over.
            start_s: if watched { 0.0 } else { pos },
            audio_langs: langs(audio, &s.audio_langs),
            sub_langs: langs(subs, &s.sub_langs),
            signs_overlay: s.signs_overlay,
            extra_args,
        };
        Ok((req, media_id))
    }

    /// Persist progress/watched state from player events.
    fn track_progress(&self, episode_id: i64, mut rx: tokio::sync::mpsc::Receiver<player::PlayerEvent>) {
        let db = self.db.clone();
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                let res = match ev {
                    player::PlayerEvent::Progress { position_s, duration_s } => {
                        sqlx::query("UPDATE episodes SET position_s = ?, duration_s = COALESCE(?, duration_s) WHERE id = ?")
                            .bind(position_s)
                            .bind(duration_s)
                            .bind(episode_id)
                            .execute(&db)
                            .await
                    }
                    player::PlayerEvent::Ended { position_s, duration_s, watched } => {
                        sqlx::query(
                            "UPDATE episodes SET watched = MAX(watched, ?), position_s = CASE WHEN ? THEN 0 ELSE ? END,
                                    duration_s = COALESCE(?, duration_s) WHERE id = ?",
                        )
                        .bind(watched)
                        .bind(watched)
                        .bind(position_s)
                        .bind(duration_s)
                        .bind(episode_id)
                        .execute(&db)
                        .await
                    }
                };
                if let Err(e) = res {
                    tracing::warn!("saving playback progress: {e}");
                } else if matches!(ev, player::PlayerEvent::Ended { watched: true, .. }) {
                    if let Err(e) = watchlist::unlist_if_watched(&db, episode_id).await {
                        tracing::warn!("updating Watch later: {e:#}");
                    }
                }
            }
        });
    }

    /// First unwatched episode with a file: what "Continue" plays.
    pub async fn next_episode(&self, media_id: i64) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM episodes WHERE media_id = ? AND watched = 0 AND file_path IS NOT NULL
             ORDER BY season = 0, season, number LIMIT 1",
        )
        .bind(media_id)
        .fetch_optional(&self.db)
        .await?)
    }

    pub async fn set_watched(&self, episode_id: i64, watched: bool) -> Result<()> {
        sqlx::query("UPDATE episodes SET watched = ?, position_s = 0 WHERE id = ?")
            .bind(watched)
            .bind(episode_id)
            .execute(&self.db)
            .await?;
        if watched {
            watchlist::unlist_if_watched(&self.db, episode_id).await?;
        }
        Ok(())
    }

    /// Per-show language overrides; empty/None falls back to Settings.
    pub async fn set_media_langs(&self, media_id: i64, audio: Option<String>, subs: Option<String>) -> Result<()> {
        let clean = |v: Option<String>| v.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        sqlx::query("UPDATE media SET audio_langs = ?, sub_langs = ? WHERE id = ?")
            .bind(clean(audio))
            .bind(clean(subs))
            .bind(media_id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Search OpenSubtitles for an episode/movie file in the preferred subtitle
    /// languages (show override or Settings), exact-file matches first.
    pub async fn find_subtitles(&self, episode_id: i64) -> Result<Vec<subs::SubtitleHit>> {
        let key = self.opensubtitles_key().await?;
        type Row = (Option<String>, i64, Option<i64>, String, String, Option<String>);
        let (file, number, season, title, kind, sub_langs): Row = sqlx::query_as(
            "SELECT e.file_path, e.number, e.season, m.title, m.kind, m.sub_langs
             FROM episodes e JOIN media m ON m.id = e.media_id WHERE e.id = ?",
        )
        .bind(episode_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no such episode"))?;

        let langs = match sub_langs.filter(|l| !l.trim().is_empty()) {
            Some(l) => l.split(',').map(|x| x.trim().to_string()).collect(),
            None => self.settings().await?.sub_langs,
        };
        let movie = kind == "movie";
        let q = subs::SubQuery {
            title,
            season: if movie { None } else { season.and_then(|s| u32::try_from(s).ok()) },
            episode: if movie { None } else { u32::try_from(number).ok() },
            moviehash: file.as_deref().and_then(|f| subs::moviehash(std::path::Path::new(f)).ok()),
            langs,
            // By title: the manual search should show everything close.
            imdb_id: None,
        };
        subs::search(&self.http, &key, &q).await
    }

    /// Download a subtitle next to the episode's video; returns the saved path.
    pub async fn download_subtitle(&self, episode_id: i64, file_id: i64, language: &str) -> Result<String> {
        let key = self.opensubtitles_key().await?;
        let file: Option<String> = sqlx::query_scalar("SELECT file_path FROM episodes WHERE id = ?")
            .bind(episode_id)
            .fetch_optional(&self.db)
            .await?
            .flatten();
        let video = file
            .map(std::path::PathBuf::from)
            .filter(|p| p.exists())
            .ok_or_else(|| anyhow::anyhow!("the video file is missing on disk"))?;
        let bytes = subs::download(&self.http, &key, file_id).await?;
        let dst = subs::sub_path(&video, language, "srt");
        std::fs::write(&dst, bytes.bytes)?;
        sqlx::query("UPDATE episodes SET subs_for = NULL WHERE id = ?").bind(episode_id).execute(&self.db).await?;
        subcheck::check(&self.db, Some(episode_id)).await?;
        Ok(dst.display().to_string())
    }

    async fn opensubtitles_key(&self) -> Result<String> {
        self.settings()
            .await?
            .opensubtitles_api_key
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("set an OpenSubtitles API key in Settings (free at opensubtitles.com/consumers)"))
    }

    async fn tmdb_key(&self) -> Result<String> {
        self.settings()
            .await?
            .tmdb_api_key
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("set a TMDB API key in Settings to search movies"))
    }

    /// Movie searches rank with the movie profile; everything else with the main one.
    pub async fn search(&self, query: &str, scope: indexers::Scope) -> Result<indexers::SearchResponse> {
        let s = self.settings().await?;
        let profile = if scope == indexers::Scope::Movies { &s.movie_profile } else { &s.profile };
        Ok(indexers::search(&self.http, query, profile, scope, s.sources()).await)
    }

    /// Search, step 1: what the query could be, from metadata. Anime from
    /// AniList; TV and movies from TMDB with a key, Cinemeta without; All
    /// asks every one and only fails if they all do.
    pub async fn find_titles(&self, query: &str, scope: indexers::Scope) -> Result<Vec<TitleHit>> {
        use indexers::Scope;
        let key = self.settings().await?.tmdb_api_key.filter(|k| !k.trim().is_empty());
        let other = |kind: MediaKind| {
            let key = key.clone();
            async move {
                match key {
                    Some(k) => tmdb::search(&self.http, &k, kind, query, None).await,
                    None => cinemeta::search(&self.http, kind, query).await,
                }
            }
        };
        let (anime, tv, movies) = futures::join!(
            async { if matches!(scope, Scope::Anime | Scope::All) { Some(anilist::search(&self.http, query).await) } else { None } },
            async { if matches!(scope, Scope::Tv | Scope::All) { Some(other(MediaKind::Series).await) } else { None } },
            async { if matches!(scope, Scope::Movies | Scope::All) { Some(other(MediaKind::Movie).await) } else { None } },
        );
        let mut lists = Vec::new();
        let mut errors = Vec::new();
        for r in [anime, tv, movies].into_iter().flatten() {
            match r {
                Ok(v) => lists.push(v.into_iter()),
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        // Several catalogs: interleave them, each in its own relevance order,
        // so a movie query doesn't sit under a page of anime (or the reverse).
        let mut metas = Vec::new();
        while !lists.is_empty() {
            lists.retain_mut(|l| l.next().map(|m| metas.push(m)).is_some());
        }
        if metas.is_empty() && !errors.is_empty() {
            anyhow::bail!(errors.join("; "));
        }
        let mut hits = Vec::new();
        for meta in metas {
            let mut hit = TitleHit { media_id: library::find_meta(&self.db, &meta).await?, meta, listed: false, followed: false, watchlist: false };
            if let Some(id) = hit.media_id {
                (hit.followed, hit.watchlist) = sqlx::query_as("SELECT followed, watchlist FROM media WHERE id = ?")
                    .bind(id)
                    .fetch_one(&self.db)
                    .await?;
                hit.listed = library::is_listed(&self.db, id).await?;
            }
            hits.push(hit);
        }
        Ok(hits)
    }

    /// Search, step 2: torrents for a picked title. Searches its main title
    /// (and one alternative title when that finds little) in the sources for
    /// its kind; results that look like the title come first, the rest are
    /// kept apart so nothing is lost when release names are odd.
    pub async fn title_releases(&self, meta: &MediaMeta) -> Result<TitleReleases> {
        use indexers::Scope;
        let s = self.settings().await?;
        let anilist = meta.source == MetaSource::Anilist;
        let scope = match meta.kind {
            _ if anilist => Scope::Anime,
            MediaKind::Movie => Scope::Movies,
            MediaKind::Series => Scope::Tv,
            MediaKind::Anime => Scope::Anime,
        };
        let profile = if scope == Scope::Movies { &s.movie_profile } else { &s.profile };
        let mut titles: Vec<String> = Vec::new();
        for t in meta.all_titles() {
            if !t.trim().is_empty() && !titles.iter().any(|x| metadata::normalize(x) == metadata::normalize(t)) {
                titles.push(t.to_string());
            }
        }
        let fits = |r: &indexers::SearchResult| {
            automation::release_fits(&titles, meta.kind, anilist, meta.year, &r.release)
        };

        let mut out = TitleReleases { media_id: library::find_meta(&self.db, meta).await?, ..Default::default() };
        let mut seen = std::collections::HashSet::new();
        let mut all = Vec::new();
        for query in titles.iter().take(2) {
            if all.iter().filter(|r| fits(r)).count() >= 5 {
                break;
            }
            let resp = indexers::search(&self.http, query, profile, scope, s.sources()).await;
            out.errors.extend(resp.errors);
            all.extend(resp.results.into_iter().filter(|r| seen.insert(r.info_hash.clone().unwrap_or_else(|| r.title.clone()))));
        }
        all.sort_by(|a, b| b.score.cmp(&a.score).then(b.seeders.cmp(&a.seeders)));
        (out.matches, out.others) = all.into_iter().partition(|r| fits(r));
        Ok(out)
    }

    /// Save a release to Watch later under a known library entry.
    pub async fn save_for(&self, media_id: i64, req: &watchlist::SaveRequest) -> Result<()> {
        let _guard = self.library_lock.lock().await;
        watchlist::attach(&self.db, media_id, req).await
    }

    /// Check a Torznab indexer's URL and key.
    pub async fn test_torznab(&self, ix: &indexers::TorznabIndexer) -> Result<()> {
        indexers::torznab::test(&self.http, ix).await
    }

    /// Start downloading a release and remember it for library import.
    pub async fn download(&self, release_name: &str, magnet: &str) -> Result<DownloadInfo> {
        record_download(&self.db, &self.torrents, None, release_name, magnet).await
    }

    /// Check all followed shows for new episodes now.
    pub async fn check_followed(&self) -> Result<Vec<automation::FollowReport>> {
        run_follow_checks(&self.db, &self.http, &self.torrents).await
    }

    pub async fn set_followed(&self, media_id: i64, followed: bool) -> Result<()> {
        sqlx::query("UPDATE media SET followed = ? WHERE id = ?")
            .bind(followed)
            .bind(media_id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Add a show that isn't on disk yet (from a metadata search), optionally following it.
    pub async fn add_media(&self, source: MetaSource, kind: MediaKind, id: i64, follow: bool) -> Result<i64> {
        let meta = match source {
            MetaSource::Anilist => anilist::by_id(&self.http, id).await?,
            MetaSource::Tmdb => tmdb::by_id(&self.http, &self.tmdb_key().await?, kind, id).await?,
            MetaSource::Imdb => cinemeta::by_id(&self.http, kind, id).await?,
        };
        let media_id = {
            let _guard = self.library_lock.lock().await;
            library::upsert_meta(&self.db, &meta, None).await?
        };
        if follow {
            self.set_followed(media_id, true).await?;
        }
        Ok(media_id)
    }

    /// Save a search result to Watch later without downloading it.
    pub async fn save_for_later(&self, req: &watchlist::SaveRequest, scope: indexers::Scope) -> Result<i64> {
        let s = self.settings().await?;
        let _guard = self.library_lock.lock().await;
        let matcher = OnlineMatcher { http: &self.http, tmdb_key: s.tmdb_api_key.clone() };
        watchlist::save(&self.db, req, scope, &matcher).await
    }

    /// Start a saved release; it leaves the list once it's downloading.
    pub async fn download_saved(&self, saved_id: i64) -> Result<DownloadInfo> {
        let r = watchlist::get(&self.db, saved_id).await?;
        let info = record_download(&self.db, &self.torrents, r.media_id, &r.title, &r.link).await?;
        watchlist::remove(&self.db, saved_id).await?;
        Ok(info)
    }

    /// "Find & download" for a Watch later entry: search its titles and start
    /// what passes the follower's strict checks (the movie, or the missing
    /// episodes / one complete batch). Anything less certain comes back as
    /// candidates to pick by hand.
    pub async fn grab_for_later(&self, media_id: i64) -> Result<automation::LaterReport> {
        type Row = (String, String, String, Option<i64>, Option<i64>, Option<String>);
        let (kind, title, alt, year, total, status): Row =
            sqlx::query_as("SELECT kind, title, alt_titles, year, total_episodes, status FROM media WHERE id = ?")
                .bind(media_id)
                .fetch_optional(&self.db)
                .await?
                .ok_or_else(|| anyhow::anyhow!("library entry not found"))?;
        let mut titles = vec![title];
        for t in serde_json::from_str::<Vec<String>>(&alt).unwrap_or_default() {
            if !titles.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                titles.push(t);
            }
        }
        let movie = kind == "movie";
        let have: std::collections::HashSet<u32> = sqlx::query_scalar::<_, i64>(
            "SELECT number FROM episodes WHERE media_id = ? AND file_path IS NOT NULL AND COALESCE(season, 1) != 0
             UNION SELECT episode FROM grabs WHERE media_id = ?",
        )
        .bind(media_id)
        .bind(media_id)
        .fetch_all(&self.db)
        .await?
        .into_iter()
        .filter_map(|n| u32::try_from(n).ok())
        .collect();
        if movie {
            let busy: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM downloads WHERE media_id = ? AND state != 'removed')",
            )
            .bind(media_id)
            .fetch_one(&self.db)
            .await?;
            anyhow::ensure!(have.is_empty() && !busy, "already downloaded or downloading");
        }

        let s = self.settings().await?;
        let (scope, profile) = match kind.as_str() {
            "movie" => (indexers::Scope::Movies, &s.movie_profile),
            "series" => (indexers::Scope::Tv, &s.profile),
            _ => (indexers::Scope::Anime, &s.profile),
        };
        let target = automation::FollowTarget {
            media_id,
            titles: titles.clone(),
            total_episodes: total.and_then(|t| u32::try_from(t).ok()),
            finished: automation::is_finished(status.as_deref()),
        };
        let year = year.and_then(|y| u32::try_from(y).ok());

        // Main title first; an alternative title only if that finds nothing to start.
        let mut report = automation::LaterReport::default();
        let mut seen = std::collections::HashSet::new();
        let mut all = Vec::new();
        for query in titles.iter().take(2) {
            let resp = indexers::search(&self.http, query, profile, scope, s.sources()).await;
            if resp.results.is_empty() && !resp.errors.is_empty() {
                report.error = Some(resp.errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("; "));
            }
            let grabs = if movie {
                automation::pick_movie(&titles, year, &resp.results, profile).into_iter().collect()
            } else {
                automation::pick_grabs(&target, &resp.results, &have, profile)
            };
            all.extend(resp.results.into_iter().filter(|r| seen.insert(r.title.clone())));
            if !grabs.is_empty() {
                let (grabbed, error) = start_grabs(&self.db, &self.torrents, media_id, &grabs).await?;
                report.grabbed = grabbed;
                report.error = error;
                break;
            }
        }
        if report.grabbed.is_empty() {
            all.sort_by(|a, b| b.score.cmp(&a.score).then(b.seeders.cmp(&a.seeders)));
            report.candidates = automation::near_misses(&titles, &all, 8);
        }
        Ok(report)
    }

    /// Start a release picked by hand for a library entry.
    pub async fn download_for(&self, media_id: i64, release_name: &str, link: &str) -> Result<DownloadInfo> {
        record_download(&self.db, &self.torrents, Some(media_id), release_name, link).await
    }

    /// "Move to later": put a download back on the Watch later list, then
    /// delete its torrent files and the library files imported from them.
    /// Episode rows keep their watch history; a later download re-imports.
    /// Returns the library entry it was filed under.
    pub async fn move_to_later(&self, info_hash: &str) -> Result<i64> {
        let s = self.settings().await?;
        let info = self
            .torrents
            .list()
            .await
            .into_iter()
            .find(|d| d.info_hash == info_hash)
            .ok_or_else(|| anyhow::anyhow!("download not found"))?;
        // Held throughout so the importer can't re-import halfway.
        let _guard = self.library_lock.lock().await;
        let row: Option<(String, String, Option<i64>)> =
            sqlx::query_as("SELECT release_name, magnet, media_id FROM downloads WHERE info_hash = ?")
                .bind(info_hash)
                .fetch_optional(&self.db)
                .await?;
        let (title, link, media_id) =
            row.unwrap_or_else(|| (info.name.clone(), format!("magnet:?xt=urn:btih:{info_hash}"), None));
        let req = watchlist::SaveRequest {
            title,
            magnet: Some(link),
            torrent_url: None,
            size_bytes: Some(info.total_bytes),
            seeders: None,
            indexer_name: String::new(),
        };
        let media_id = match media_id {
            Some(id) => {
                watchlist::attach(&self.db, id, &req).await?;
                id
            }
            None => {
                let matcher = OnlineMatcher { http: &self.http, tmdb_key: s.tmdb_api_key.clone() };
                watchlist::save(&self.db, &req, indexers::Scope::All, &matcher).await?
            }
        };

        // Found before the torrent's files go: hardlinks are recognized by identity.
        let videos: Vec<String> =
            sqlx::query_scalar("SELECT file_path FROM episodes WHERE media_id = ? AND file_path IS NOT NULL")
                .bind(media_id)
                .fetch_all(&self.db)
                .await?;
        let videos: Vec<std::path::PathBuf> = videos.into_iter().map(Into::into).collect();
        let copies = library::imported_copies(std::path::Path::new(&info.content_path), &videos);

        self.torrents.remove(info_hash, true).await?;
        mark_removed(&self.db, info_hash).await?;
        let failed = self.delete_library_files(&copies, &s.library_dir).await?;
        sqlx::query("UPDATE downloads SET imported_at = NULL, import_error = NULL WHERE info_hash = ?")
            .bind(info_hash)
            .execute(&self.db)
            .await?;
        anyhow::ensure!(failed.is_empty(), "saved for later, but couldn't delete {}", failed.join("; "));
        Ok(media_id)
    }

    /// Delete everything of a library entry: its files, their subtitle/audio
    /// sidecars, and the torrents they came from (with the downloaded files).
    /// The entry and its watch history are kept; `later` puts it on (or takes
    /// it off) Watch later at the same time, None leaves that as it is. Not
    /// followed and not on the list, it's hidden from the Library. `dry_run`
    /// only reports what would go, for the confirmation dialog.
    pub async fn delete_media(&self, media_id: i64, dry_run: bool, later: Option<bool>) -> Result<DeletePlan> {
        self.delete(media_id, None, dry_run, later).await
    }

    /// Delete one episode's file and sidecars. Its torrent goes only when no
    /// other file in the library still comes from it (season packs).
    pub async fn delete_episode(&self, episode_id: i64, dry_run: bool) -> Result<DeletePlan> {
        let media_id: i64 = sqlx::query_scalar("SELECT media_id FROM episodes WHERE id = ?")
            .bind(episode_id)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| anyhow::anyhow!("episode not found"))?;
        self.delete(media_id, Some(episode_id), dry_run, None).await
    }

    async fn delete(&self, media_id: i64, only: Option<i64>, dry_run: bool, later: Option<bool>) -> Result<DeletePlan> {
        use std::path::{Path, PathBuf};
        let s = self.settings().await?;
        // Held throughout so the importer can't re-import halfway.
        let _guard = self.library_lock.lock().await;
        let (followed, watchlist): (bool, bool) = sqlx::query_as("SELECT followed, watchlist FROM media WHERE id = ?")
            .bind(media_id)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| anyhow::anyhow!("not in the library"))?;
        let rows: Vec<(i64, Option<i64>, i64, String)> = sqlx::query_as(
            "SELECT id, season, number, file_path FROM episodes WHERE media_id = ? AND file_path IS NOT NULL",
        )
        .bind(media_id)
        .fetch_all(&self.db)
        .await?;
        let targets: Vec<_> = rows.iter().filter(|r| only.is_none() || only == Some(r.0)).collect();
        let all: Vec<PathBuf> = rows.iter().map(|r| PathBuf::from(&r.3)).collect();
        let doomed: Vec<PathBuf> = targets.iter().map(|r| PathBuf::from(&r.3)).collect();

        // Downloads for this entry that haven't produced a library file yet.
        let pending: Vec<String> = if only.is_none() {
            sqlx::query_scalar("SELECT info_hash FROM downloads WHERE media_id = ? AND state != 'removed' AND info_hash IS NOT NULL")
                .bind(media_id)
                .fetch_all(&self.db)
                .await?
        } else {
            Vec::new()
        };

        let mut plan = DeletePlan { followed, watchlist, ..Default::default() };
        let mut remove: Vec<(String, PathBuf)> = Vec::new();
        for t in self.torrents.list().await {
            let fed: Vec<PathBuf> = library::imported_copies(Path::new(&t.content_path), &all)
                .into_iter()
                .filter(|p| all.contains(p))
                .collect();
            let hit = fed.iter().any(|p| doomed.contains(p));
            if fed.iter().all(|p| doomed.contains(p)) && (hit || pending.contains(&t.info_hash)) {
                plan.torrents.push(t.name.clone());
                remove.push((t.info_hash.clone(), PathBuf::from(&t.content_path)));
            } else if hit {
                plan.kept_torrents.push(t.name.clone());
            }
        }

        // Only files in the library or inside a torrent being removed are
        // ever deleted; anything else is reported and left alone.
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let roots: Vec<PathBuf> =
            std::iter::once(canon(&s.library_dir)).chain(remove.iter().map(|(_, c)| canon(c))).collect();
        let mut files = Vec::new();
        for v in doomed.iter().filter(|v| v.is_file()) {
            for f in std::iter::once(v.clone()).chain(library::sidecars(v)) {
                let f_canon = canon(&f);
                if roots.iter().any(|r| f_canon.starts_with(r)) {
                    files.push(f);
                } else {
                    plan.skipped.push(f.display().to_string());
                }
            }
        }
        plan.files = files.iter().map(|f| f.display().to_string()).collect();
        if dry_run {
            return Ok(plan);
        }

        for (hash, _) in &remove {
            self.torrents.remove(hash, true).await?;
            mark_removed(&self.db, hash).await?;
        }
        let failed = self.delete_library_files(&files, &s.library_dir).await?;
        for (id, season, number, path) in &targets {
            if Path::new(path).is_file() {
                continue;
            }
            // Missing files count as deleted too.
            sqlx::query("UPDATE episodes SET file_path = NULL WHERE id = ?").bind(id).execute(&self.db).await?;
            // So the follower doesn't download it again.
            if followed && *season != Some(0) {
                sqlx::query("INSERT OR IGNORE INTO grabs (media_id, episode, release_name) VALUES (?, ?, 'deleted from library')")
                    .bind(media_id)
                    .bind(number)
                    .execute(&self.db)
                    .await?;
            }
        }
        match later {
            Some(true) => watchlist::list_media(&self.db, media_id).await?,
            Some(false) => watchlist::unlist(&self.db, media_id).await?,
            None => {}
        }
        plan.listed = library::is_listed(&self.db, media_id).await?;
        anyhow::ensure!(failed.is_empty(), "couldn't delete {}", failed.join("; "));
        Ok(plan)
    }

    /// Delete library files and clear the episodes pointing at them. Returns
    /// the ones that couldn't be deleted.
    async fn delete_library_files(&self, files: &[std::path::PathBuf], library_dir: &std::path::Path) -> Result<Vec<String>> {
        let mut failed = Vec::new();
        for f in files {
            if let Err(e) = std::fs::remove_file(f) {
                failed.push(format!("{}: {e}", f.display()));
                continue;
            }
            sqlx::query("UPDATE episodes SET file_path = NULL WHERE file_path = ?")
                .bind(f.to_string_lossy().as_ref())
                .execute(&self.db)
                .await?;
            library::remove_empty_parents(f, library_dir);
        }
        Ok(failed)
    }

    pub async fn remove_saved(&self, saved_id: i64) -> Result<()> {
        watchlist::remove(&self.db, saved_id).await
    }

    pub async fn set_watch_later(&self, media_id: i64, on: bool) -> Result<()> {
        if on {
            watchlist::list_media(&self.db, media_id).await
        } else {
            watchlist::unlist(&self.db, media_id).await
        }
    }

    /// Token background tasks must select on; cancelled by [`Core::shutdown`].
    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    pub async fn settings(&self) -> Result<Settings> {
        Settings::load(&self.db).await
    }

    pub async fn save_settings(&self, s: &Settings) -> Result<()> {
        let old = self.settings().await?;
        s.save(&self.db).await?;
        self.torrents.reconfigure(EngineConfig::from_settings(self.paths.torrent_state_dir(), s)).await;
        if old.sync_devices != s.sync_devices || old.device_name != s.device_name {
            self.restart_devices(s).await?;
        }
        Ok(())
    }

    /// Stops device sync and starts it again if the settings say so.
    async fn restart_devices(&self, s: &Settings) -> Result<()> {
        let mut slot = self.devices.lock().await;
        if let Some(old) = slot.take() {
            old.stop();
        }
        if !s.sync_devices {
            return Ok(());
        }
        let name = s.device_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(sync::default_device_name);
        let mut cfg = around::Config::new(self.paths.data_dir.join("around"), name, sync::APP);
        // Only syncing records: no browser downloads from this device.
        cfg.browser_port = None;
        *slot = Some(sync::DeviceSync::start(self.db.clone(), self.library_lock.clone(), cfg, &self.shutdown).await?);
        Ok(())
    }

    /// Paired devices, nearby devices showing a code, and this device's own code.
    pub async fn devices(&self) -> sync::DevicesView {
        self.devices.lock().await.as_ref().map_or_else(sync::DevicesView::off, |d| d.view())
    }

    /// Runs `f` on the running device sync, or fails if it's switched off.
    async fn with_devices<T>(&self, f: impl AsyncFnOnce(&sync::DeviceSync) -> Result<T>) -> Result<T> {
        let slot = self.devices.lock().await;
        let d = slot.as_ref().ok_or_else(|| anyhow::anyhow!("device sync is off (Settings → Devices)"))?;
        f(d).await
    }

    pub async fn pair_show_code(&self) -> Result<String> {
        self.with_devices(async |d| d.show_code()).await
    }

    pub async fn pair_cancel(&self) -> Result<()> {
        self.with_devices(async |d| d.cancel_code()).await
    }

    pub async fn pair_join(&self, host: &str, code: &str) -> Result<String> {
        self.with_devices(async |d| d.join(host, code).await).await
    }

    pub async fn forget_device(&self, id: &str) -> Result<()> {
        self.with_devices(async |d| d.forget(id)).await
    }

    pub async fn ban_device(&self, id: &str) -> Result<()> {
        self.with_devices(async |d| d.ban(id)).await
    }

    pub async fn sync_devices_now(&self) -> Result<usize> {
        self.with_devices(async |d| d.sync_now().await).await
    }

    /// Stop torrents and all background work, then close the database. Idempotent.
    pub async fn shutdown(&self) {
        self.player.stop().await;
        self.torrents.shutdown().await;
        if let Some(d) = self.devices.lock().await.take() {
            d.stop();
        }
        self.shutdown.cancel();
        self.db.close().await;
        tracing::info!("sea_core shut down");
    }
}

/// What a library delete removes; a dry run returns it for the confirmation.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DeletePlan {
    /// Library files: videos and their subtitle/audio sidecars.
    pub files: Vec<String>,
    /// Torrents removed together with their downloaded files.
    pub torrents: Vec<String>,
    /// Torrents kept because other library files still come from them.
    pub kept_torrents: Vec<String>,
    /// Files outside the library and the removed torrents: never deleted.
    pub skipped: Vec<String>,
    /// The entry is followed / on Watch later (before the delete).
    pub followed: bool,
    pub watchlist: bool,
    /// The Library still shows the entry afterwards (followed, on Watch
    /// later, or files left). Otherwise it's hidden; its history is kept.
    pub listed: bool,
}

/// A title found in Search, and whether it's already a library entry.
#[derive(Debug, Clone, Serialize)]
pub struct TitleHit {
    #[serde(flatten)]
    pub meta: MediaMeta,
    pub media_id: Option<i64>,
    /// The Library shows that entry (it may exist but be hidden).
    pub listed: bool,
    pub followed: bool,
    pub watchlist: bool,
}

/// Torrents for a title picked in Search.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TitleReleases {
    /// The library entry for this title, if there is one already.
    pub media_id: Option<i64>,
    /// Results that look like the title, best first.
    pub matches: Vec<indexers::SearchResult>,
    /// Everything else the search returned.
    pub others: Vec<indexers::SearchResult>,
    pub errors: Vec<indexers::IndexerError>,
}

/// A torrent as the Downloads page shows it.
#[derive(Debug, Clone, Serialize)]
pub struct DownloadView {
    #[serde(flatten)]
    pub info: DownloadInfo,
    /// Across every session, not just since the app started.
    pub uploaded_total: u64,
    pub downloaded_total: u64,
    pub total_ratio: f64,
    /// Seconds spent downloading or seeding, across sessions.
    pub active_secs: u64,
    pub added_at: Option<String>,
    pub imported_at: Option<String>,
    pub import_error: Option<String>,
    pub media_id: Option<i64>,
}

async fn record_download(
    db: &SqlitePool,
    torrents: &TorrentEngine,
    media_id: Option<i64>,
    release_name: &str,
    link: &str,
) -> Result<DownloadInfo> {
    let info = torrents.add(link).await?;
    sqlx::query(
        "INSERT INTO downloads (release_name, magnet, info_hash, state, save_path, media_id) VALUES (?, ?, ?, 'added', ?, ?)
         ON CONFLICT(info_hash) DO UPDATE SET state = 'added', media_id = COALESCE(downloads.media_id, excluded.media_id)",
    )
    .bind(release_name)
    .bind(link)
    .bind(&info.info_hash)
    .bind(&info.path)
    .bind(media_id)
    .execute(db)
    .await?;
    Ok(info)
}

/// Start picked releases for a library entry and record which episodes they
/// cover, so the follower doesn't grab them again. Returns the names started
/// and the last error.
async fn start_grabs(
    db: &SqlitePool,
    torrents: &TorrentEngine,
    media_id: i64,
    grabs: &[automation::Grab],
) -> Result<(Vec<String>, Option<String>)> {
    let mut grabbed = Vec::new();
    let mut error = None;
    for grab in grabs {
        let r = &grab.result;
        let Some(link) = r.magnet.as_deref().or(r.torrent_url.as_deref()) else { continue };
        // Metadata for a magnet can take a while; don't let one dead torrent stall the rest.
        let added = tokio::time::timeout(Duration::from_secs(120), record_download(db, torrents, Some(media_id), &r.title, link)).await;
        match added {
            Ok(Ok(info)) => {
                for ep in &grab.episodes {
                    sqlx::query("INSERT OR IGNORE INTO grabs (media_id, episode, info_hash, release_name) VALUES (?, ?, ?, ?)")
                        .bind(media_id)
                        .bind(ep)
                        .bind(&info.info_hash)
                        .bind(&r.title)
                        .execute(db)
                        .await?;
                }
                grabbed.push(r.title.clone());
            }
            Ok(Err(e)) => error = Some(format!("{}: {e:#}", r.title)),
            Err(_) => error = Some(format!("{}: timed out fetching torrent metadata", r.title)),
        }
    }
    Ok((grabbed, error))
}

async fn mark_removed(db: &SqlitePool, info_hash: &str) -> Result<()> {
    sqlx::query("UPDATE downloads SET state = 'removed' WHERE info_hash = ?").bind(info_hash).execute(db).await?;
    Ok(())
}

/// The engine lost its torrent list: add back every download that wasn't
/// removed and hasn't been imported yet. Existing files are rechecked, not
/// fetched again.
async fn readd_unfinished(db: SqlitePool, torrents: Arc<TorrentEngine>, token: CancellationToken) {
    let rows: Vec<(String, String)> = match sqlx::query_as(
        "SELECT release_name, magnet FROM downloads WHERE state != 'removed' AND imported_at IS NULL AND import_error IS NULL",
    )
    .fetch_all(&db)
    .await
    {
        Ok(rows) => rows,
        Err(e) => return tracing::warn!("listing downloads to re-add: {e}"),
    };
    let torrents = &torrents;
    let adds = rows.iter().map(|(name, link)| async move {
        // Magnets wait for metadata; a dead one shouldn't hang the rest.
        match tokio::time::timeout(Duration::from_secs(300), torrents.add(link)).await {
            Ok(Ok(_)) => tracing::info!("re-added {name}"),
            Ok(Err(e)) => tracing::warn!("re-adding {name}: {e:#}"),
            Err(_) => tracing::warn!("re-adding {name}: timed out fetching metadata"),
        }
    });
    tokio::select! {
        _ = token.cancelled() => {}
        _ = futures::future::join_all(adds) => {}
    }
}

/// Search every followed show and download missing episodes.
async fn run_follow_checks(db: &SqlitePool, http: &http::Http, torrents: &TorrentEngine) -> Result<Vec<automation::FollowReport>> {
    let settings = Settings::load(db).await?;
    let profile = settings.profile.clone();
    type Row = (i64, String, String, Option<i64>, Option<String>, String);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, title, alt_titles, total_episodes, status, kind FROM media WHERE followed = 1 AND kind != 'movie'",
    )
    .fetch_all(db)
    .await?;

    let mut reports = Vec::new();
    for (media_id, title, alt, total, status, kind) in rows {
        let scope = if kind == "series" { indexers::Scope::Tv } else { indexers::Scope::Anime };
        let mut titles = vec![title.clone()];
        titles.extend(serde_json::from_str::<Vec<String>>(&alt).unwrap_or_default());
        let target = automation::FollowTarget {
            media_id,
            titles,
            total_episodes: total.and_then(|t| u32::try_from(t).ok()),
            finished: status.as_deref() == Some("FINISHED"),
        };
        let mut report = automation::FollowReport { media_id, title: title.clone(), grabbed: vec![], error: None };

        let have: std::collections::HashSet<u32> = sqlx::query_scalar::<_, i64>(
            "SELECT number FROM episodes WHERE media_id = ? AND file_path IS NOT NULL
             UNION SELECT episode FROM grabs WHERE media_id = ?",
        )
        .bind(media_id)
        .bind(media_id)
        .fetch_all(db)
        .await?
        .into_iter()
        .filter_map(|n| u32::try_from(n).ok())
        .collect();

        let resp = indexers::search(http, &title, &profile, scope, settings.sources()).await;
        if resp.results.is_empty() && !resp.errors.is_empty() {
            report.error = Some(resp.errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("; "));
        }
        let grabs = automation::pick_grabs(&target, &resp.results, &have, &profile);
        let (grabbed, error) = start_grabs(db, torrents, media_id, &grabs).await?;
        report.grabbed = grabbed;
        report.error = error.or(report.error);
        sqlx::query("UPDATE media SET last_checked = datetime('now') WHERE id = ?").bind(media_id).execute(db).await?;
        reports.push(report);
    }
    Ok(reports)
}
