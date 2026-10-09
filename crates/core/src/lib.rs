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
pub mod scoring;
pub mod settings;
pub mod subs;
pub mod torrent;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use library::{ImportResult, MediaDetail, MediaSummary, OnlineMatcher, ScanReport};
use metadata::{anilist, tmdb, MediaKind, MediaMeta, MetaSource};
pub use settings::Settings;
use torrent::{DownloadInfo, EngineConfig, TorrentEngine};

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
    shutdown: CancellationToken,
}

impl Core {
    pub async fn start(paths: paths::AppPaths) -> Result<Self> {
        std::fs::create_dir_all(&paths.data_dir)?;
        let db = db::open(&paths.db_file()).await?;
        let shutdown = CancellationToken::new();
        let http = Arc::new(http::Http::new(db.clone(), shutdown.clone())?);
        let mut settings = Settings::load(&db).await?;
        // No home dir (Android) gives a relative default; anchor it in our data dir.
        if settings.library_dir.is_relative() {
            settings.library_dir = paths.data_dir.join(&settings.library_dir);
            settings.save(&db).await?;
        }
        let torrents = TorrentEngine::start(EngineConfig::from_settings(paths.torrent_state_dir(), &settings), shutdown.clone());
        let player = Arc::new(player::Player::new(paths.data_dir.join("ipc"), shutdown.clone()));
        let core = Self { db, paths, http, torrents, player, library_lock: Arc::new(Mutex::new(())), shutdown };
        core.spawn_importer();
        core.spawn_follower();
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

    /// Every 15s while the app is open, import finished downloads.
    fn spawn_importer(&self) {
        let (db, http, torrents, lock, token) =
            (self.db.clone(), self.http.clone(), self.torrents.clone(), self.library_lock.clone(), self.shutdown.clone());
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(15));
            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tick.tick() => {}
                }
                let Ok(s) = Settings::load(&db).await else { continue };
                if !s.auto_import {
                    continue;
                }
                let downloads = torrents.list().await;
                let _guard = lock.lock().await;
                let matcher = OnlineMatcher { http: &http, tmdb_key: s.tmdb_api_key.clone() };
                match library::import_finished(&db, &s.library_dir, &downloads, &matcher).await {
                    Ok(done) => {
                        for r in done {
                            tracing::info!("imported {}: {:?}", r.info_hash, r.error);
                        }
                    }
                    Err(e) => tracing::warn!("import failed: {e:#}"),
                }
            }
        });
    }

    pub async fn scan_library(&self) -> Result<ScanReport> {
        let s = self.settings().await?;
        let _guard = self.library_lock.lock().await;
        let matcher = OnlineMatcher { http: &self.http, tmdb_key: s.tmdb_api_key.clone() };
        library::scan(&self.db, &s.library_dir, &matcher).await
    }

    pub async fn import_now(&self) -> Result<Vec<ImportResult>> {
        let s = self.settings().await?;
        let downloads = self.torrents.list().await;
        let _guard = self.library_lock.lock().await;
        let matcher = OnlineMatcher { http: &self.http, tmdb_key: s.tmdb_api_key.clone() };
        library::import_finished(&self.db, &s.library_dir, &downloads, &matcher).await
    }

    pub async fn library(&self) -> Result<Vec<MediaSummary>> {
        library::list(&self.db).await
    }

    pub async fn media(&self, id: i64) -> Result<MediaDetail> {
        library::get(&self.db, id).await
    }

    /// Search metadata for the "fix match" dialog.
    pub async fn metadata_search(&self, source: MetaSource, kind: MediaKind, query: &str) -> Result<Vec<MediaMeta>> {
        match source {
            MetaSource::Anilist => anilist::search(&self.http, query).await,
            MetaSource::Tmdb => tmdb::search(&self.http, &self.tmdb_key().await?, kind, query, None).await,
        }
    }

    /// User picked a match: fetch full metadata and pin it (rescans won't change it).
    pub async fn set_match(&self, media_id: i64, source: MetaSource, kind: MediaKind, id: i64) -> Result<MediaDetail> {
        let meta = match source {
            MetaSource::Anilist => anilist::by_id(&self.http, id).await?,
            MetaSource::Tmdb => tmdb::by_id(&self.http, &self.tmdb_key().await?, kind, id).await?,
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
        type Row = (Option<String>, f64, bool, i64, Option<i64>, i64, String, String, Option<String>, Option<String>);
        let row: Option<Row> = sqlx::query_as(
            "SELECT e.file_path, e.position_s, e.watched, e.number, e.season, m.id, m.title, m.kind, m.audio_langs, m.sub_langs
             FROM episodes e JOIN media m ON m.id = e.media_id WHERE e.id = ?",
        )
        .bind(episode_id)
        .fetch_optional(&self.db)
        .await?;
        let Some((file, pos, watched, number, season, media_id, title, kind, audio, subs)) = row else {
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
                    player::PlayerEvent::Progress { position_s, .. } => {
                        sqlx::query("UPDATE episodes SET position_s = ? WHERE id = ?")
                            .bind(position_s)
                            .bind(episode_id)
                            .execute(&db)
                            .await
                    }
                    player::PlayerEvent::Ended { position_s, watched, .. } => {
                        sqlx::query(
                            "UPDATE episodes SET watched = MAX(watched, ?), position_s = CASE WHEN ? THEN 0 ELSE ? END WHERE id = ?",
                        )
                        .bind(watched)
                        .bind(watched)
                        .bind(position_s)
                        .bind(episode_id)
                        .execute(&db)
                        .await
                    }
                };
                if let Err(e) = res {
                    tracing::warn!("saving playback progress: {e}");
                }
            }
        });
    }

    /// First unwatched episode with a file: what "Continue" plays.
    pub async fn next_episode(&self, media_id: i64) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM episodes WHERE media_id = ? AND watched = 0 AND file_path IS NOT NULL
             ORDER BY season, number LIMIT 1",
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
        std::fs::write(&dst, bytes)?;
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

    /// Token background tasks must select on; cancelled by [`Core::shutdown`].
    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    pub async fn settings(&self) -> Result<Settings> {
        Settings::load(&self.db).await
    }

    pub async fn save_settings(&self, s: &Settings) -> Result<()> {
        s.save(&self.db).await?;
        self.torrents.reconfigure(EngineConfig::from_settings(self.paths.torrent_state_dir(), s)).await;
        Ok(())
    }

    /// Stop torrents and all background work, then close the database. Idempotent.
    pub async fn shutdown(&self) {
        self.player.stop().await;
        self.torrents.shutdown().await;
        self.shutdown.cancel();
        self.db.close().await;
        tracing::info!("sea_core shut down");
    }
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
         ON CONFLICT(info_hash) DO UPDATE SET media_id = COALESCE(downloads.media_id, excluded.media_id)",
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
        for grab in automation::pick_grabs(&target, &resp.results, &have, &profile) {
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
                    report.grabbed.push(r.title.clone());
                }
                Ok(Err(e)) => report.error = Some(format!("{}: {e:#}", r.title)),
                Err(_) => report.error = Some(format!("{}: timed out fetching torrent metadata", r.title)),
            }
        }
        sqlx::query("UPDATE media SET last_checked = datetime('now') WHERE id = ?").bind(media_id).execute(db).await?;
        reports.push(report);
    }
    Ok(reports)
}
