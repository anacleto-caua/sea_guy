use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::indexers::{IndexerId, Sources, TorznabIndexer};
use crate::scoring::Profile;

const KEY: &str = "app";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub library_dir: PathBuf,
    /// Preferred audio languages, in order (ISO 639-2, as mpv expects).
    pub audio_langs: Vec<String>,
    pub sub_langs: Vec<String>,
    /// When a release splits dialogue and "Signs & Songs" into two tracks,
    /// show the signs on top of the dialogue (mpv's secondary subtitle).
    pub signs_overlay: bool,
    /// Network interface torrents must use (e.g. the VPN adapter). If set and
    /// the interface is missing, torrents refuse to start.
    pub bind_interface: Option<String>,
    /// KiB/s, 0 = unlimited.
    pub download_limit: u32,
    pub upload_limit: u32,
    /// Keep running in the tray while downloads are active instead of exiting on close.
    pub keep_in_tray: bool,
    pub tmdb_api_key: Option<String>,
    /// Release preferences used to rank search results and auto-grab.
    pub profile: Profile,
    /// Link finished downloads into the library automatically.
    pub auto_import: bool,
    /// Path to mpv; None = auto-detect.
    pub mpv_path: Option<String>,
    /// Minutes between new-episode checks for followed shows; 0 = off.
    pub follow_interval_min: u32,
    /// opensubtitles.com consumer API key, for downloading subtitles.
    pub opensubtitles_api_key: Option<String>,
    /// Download subtitles for files that have none in the preferred
    /// languages (needs the API key; only exact or IMDb-identified matches).
    pub auto_subs: bool,
    /// Release preferences for movie searches (TV/anime use `profile`).
    pub movie_profile: Profile,
    /// Extra Torznab indexers (Jackett, Prowlarr, ...).
    pub torznab: Vec<TorznabIndexer>,
    /// Built-in sources the user switched off.
    pub disabled_indexers: Vec<IndexerId>,
    /// Forward the torrent port on the router via UPnP (ignored with a VPN interface set).
    pub upnp: bool,
    /// Sync Watch later and watch progress with paired devices on the local network.
    pub sync_devices: bool,
    /// How this device shows up on the others; None = the computer's name.
    pub device_name: Option<String>,
}

impl Settings {
    pub fn sources(&self) -> Sources<'_> {
        Sources { disabled: &self.disabled_indexers, torznab: &self.torznab }
    }
}

impl Default for Settings {
    fn default() -> Self {
        // A folder of our own: never share one with other tools' downloads.
        let library_dir = directories::UserDirs::new()
            .map(|d| d.video_dir().unwrap_or(d.home_dir()).join("sea_guy"))
            .unwrap_or_else(|| PathBuf::from("media"));
        Self {
            library_dir,
            audio_langs: vec!["jpn".into(), "eng".into()],
            sub_langs: vec!["eng".into()],
            signs_overlay: true,
            bind_interface: None,
            download_limit: 0,
            upload_limit: 0,
            keep_in_tray: false,
            tmdb_api_key: None,
            profile: Profile::default(),
            auto_import: true,
            mpv_path: None,
            follow_interval_min: 30,
            opensubtitles_api_key: None,
            auto_subs: true,
            movie_profile: Profile::movies(),
            torznab: Vec::new(),
            disabled_indexers: Vec::new(),
            upnp: true,
            sync_devices: false,
            device_name: None,
        }
    }
}

impl Settings {
    pub async fn load(db: &SqlitePool) -> Result<Self> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
            .bind(KEY)
            .fetch_optional(db)
            .await?;
        Ok(match row {
            Some((json,)) => serde_json::from_str(&json)?,
            None => Self::default(),
        })
    }

    /// False until settings are saved the first time.
    pub async fn exists(db: &SqlitePool) -> Result<bool> {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM settings WHERE key = ?").bind(KEY).fetch_one(db).await?;
        Ok(n > 0)
    }

    pub async fn save(&self, db: &SqlitePool) -> Result<()> {
        sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(KEY)
            .bind(serde_json::to_string(self)?)
            .execute(db)
            .await?;
        Ok(())
    }
}
