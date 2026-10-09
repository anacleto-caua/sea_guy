//! sea_core: everything except the UI. No Tauri dependency so it can be reused
//! from the desktop shell, a future Android build, or a CLI.

pub mod db;
pub mod http;
pub mod indexers;
pub mod net;
pub mod parser;
pub mod paths;
pub mod scoring;
pub mod settings;
pub mod torrent;

use std::sync::Arc;

use anyhow::Result;
use sqlx::SqlitePool;
use tokio_util::sync::CancellationToken;

pub use settings::Settings;
use torrent::{DownloadInfo, EngineConfig, TorrentEngine};

/// Owns every long-lived resource. When this is shut down, nothing of
/// sea_guy keeps running: this is the kill switch.
pub struct Core {
    pub db: SqlitePool,
    pub paths: paths::AppPaths,
    pub http: http::Http,
    pub torrents: Arc<TorrentEngine>,
    shutdown: CancellationToken,
}

impl Core {
    pub async fn start(paths: paths::AppPaths) -> Result<Self> {
        std::fs::create_dir_all(&paths.data_dir)?;
        let db = db::open(&paths.db_file()).await?;
        let shutdown = CancellationToken::new();
        let http = http::Http::new(db.clone(), shutdown.clone())?;
        let settings = Settings::load(&db).await?;
        let torrents = TorrentEngine::start(EngineConfig::from_settings(paths.torrent_state_dir(), &settings), shutdown.clone());
        Ok(Self { db, paths, http, torrents, shutdown })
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
