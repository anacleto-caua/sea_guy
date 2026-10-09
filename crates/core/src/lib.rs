//! sea_core: everything except the UI. No Tauri dependency so it can be reused
//! from the desktop shell, a future Android build, or a CLI.

pub mod db;
pub mod http;
pub mod indexers;
pub mod library;
pub mod metadata;
pub mod net;
pub mod parser;
pub mod paths;
pub mod scoring;
pub mod settings;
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
        let settings = Settings::load(&db).await?;
        let torrents = TorrentEngine::start(EngineConfig::from_settings(paths.torrent_state_dir(), &settings), shutdown.clone());
        let core = Self { db, paths, http, torrents, library_lock: Arc::new(Mutex::new(())), shutdown };
        core.spawn_importer();
        Ok(core)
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

    async fn tmdb_key(&self) -> Result<String> {
        self.settings()
            .await?
            .tmdb_api_key
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("set a TMDB API key in Settings to search movies"))
    }

    pub async fn search(&self, query: &str) -> Result<indexers::SearchResponse> {
        let profile = self.settings().await?.profile;
        Ok(indexers::search(&self.http, query, &profile).await)
    }

    /// Start downloading a release and remember it for library import.
    pub async fn download(&self, release_name: &str, magnet: &str) -> Result<DownloadInfo> {
        let info = self.torrents.add(magnet).await?;
        sqlx::query(
            "INSERT INTO downloads (release_name, magnet, info_hash, state, save_path) VALUES (?, ?, ?, 'added', ?)
             ON CONFLICT(info_hash) DO NOTHING",
        )
        .bind(release_name)
        .bind(magnet)
        .bind(&info.info_hash)
        .bind(&info.path)
        .execute(&self.db)
        .await?;
        Ok(info)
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
        self.torrents.shutdown().await;
        self.shutdown.cancel();
        self.db.close().await;
        tracing::info!("sea_core shut down");
    }
}
