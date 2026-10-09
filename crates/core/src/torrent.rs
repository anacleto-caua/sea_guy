//! Built-in BitTorrent engine (librqbit) with a VPN guard.
//!
//! The guard is the network kill switch: if a bind interface is configured
//! and it disappears, the whole librqbit session is stopped (no DHT, no
//! trackers, no peers) until the interface comes back. On Linux/macOS the
//! session's sockets are additionally bound to that interface; Windows has
//! no per-socket binding in librqbit, so there the guard is the only line.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::DhtPersistenceConfig;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig, TorrentStatsState,
};
use serde::Serialize;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::{net, Settings};

#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    /// librqbit's own state (session.json, DHT table, fastresume).
    pub state_dir: PathBuf,
    pub download_dir: PathBuf,
    pub interface: Option<String>,
    /// KiB/s, 0 = unlimited.
    pub download_kib: u32,
    pub upload_kib: u32,
    /// Ask the router to forward our listen port, so peers can connect to us
    /// (without it, seeding mostly doesn't happen behind NAT).
    pub upnp: bool,
}

impl EngineConfig {
    pub fn from_settings(state_dir: PathBuf, s: &Settings) -> Self {
        Self {
            state_dir,
            download_dir: s.library_dir.join("Downloads"),
            interface: s.bind_interface.clone().filter(|i| !i.trim().is_empty()),
            download_kib: s.download_limit,
            upload_kib: s.upload_limit,
            upnp: s.upnp,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum EngineStatus {
    Starting,
    Running,
    Blocked { reason: String },
    Failed { error: String },
    Stopped,
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    #[default]
    Initializing,
    Downloading,
    Seeding,
    Paused,
    Error,
    /// Engine stopped by the VPN guard; last known numbers shown.
    Blocked,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DownloadInfo {
    pub info_hash: String,
    pub name: String,
    pub state: DownloadState,
    /// 0.0..=1.0
    pub progress: f64,
    pub total_bytes: u64,
    pub done_bytes: u64,
    /// Uploaded since the app started (librqbit doesn't persist it).
    pub uploaded_bytes: u64,
    /// Downloaded from peers since the app started.
    pub fetched_bytes: u64,
    pub ratio: f64,
    /// Connected peers.
    pub peers: u32,
    /// Bytes per second.
    pub down_speed: u64,
    pub up_speed: u64,
    pub eta_secs: Option<u64>,
    /// Folder the torrent writes into.
    pub path: String,
    /// The content itself: the file of a single-file torrent, else `path`.
    pub content_path: String,
    pub error: Option<String>,
}

/// Engine-wide numbers for the Downloads header.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SessionInfo {
    pub uptime_secs: u64,
    pub uploaded_bytes: u64,
    pub fetched_bytes: u64,
    pub peers: u32,
    pub down_speed: u64,
    pub up_speed: u64,
}

struct Inner {
    session: Option<Arc<Session>>,
    cfg: EngineConfig,
    status: EngineStatus,
    /// Last snapshot, served while the session is down.
    last: Vec<DownloadInfo>,
    /// The session started without its saved torrent list (see `set_aside_broken_session`).
    reset: bool,
}

pub struct TorrentEngine {
    inner: Mutex<Inner>,
    shutdown: CancellationToken,
}

impl TorrentEngine {
    /// Starts the guard loop; the session itself comes up on the first tick
    /// if the network is allowed.
    pub fn start(cfg: EngineConfig, shutdown: CancellationToken) -> Arc<Self> {
        let engine = Arc::new(Self {
            inner: Mutex::new(Inner { session: None, cfg, status: EngineStatus::Starting, last: Vec::new(), reset: false }),
            shutdown,
        });
        let guard = engine.clone();
        tokio::spawn(async move { guard.guard_loop().await });
        engine
    }

    pub async fn status(&self) -> EngineStatus {
        self.inner.lock().await.status.clone()
    }

    /// True once after the session came up with its torrent list reset, so
    /// the caller can add back what it knows about.
    pub async fn take_reset(&self) -> bool {
        std::mem::take(&mut self.inner.lock().await.reset)
    }

    /// Apply changed settings. Interface/folder changes restart the session;
    /// rate limits apply live.
    pub async fn reconfigure(&self, cfg: EngineConfig) {
        let mut g = self.inner.lock().await;
        let restart = g.cfg.interface != cfg.interface || g.cfg.download_dir != cfg.download_dir || g.cfg.upnp != cfg.upnp;
        g.cfg = cfg;
        if restart {
            if let Some(s) = g.session.take() {
                s.stop().await;
            }
            g.status = EngineStatus::Starting;
        } else if let Some(s) = &g.session {
            s.ratelimits.set_download_bps(kib(g.cfg.download_kib));
            s.ratelimits.set_upload_bps(kib(g.cfg.upload_kib));
        }
        if matches!(g.status, EngineStatus::Failed { .. }) {
            g.status = EngineStatus::Starting;
        }
    }

    /// Add a magnet link or .torrent URL. For magnets this waits for metadata.
    pub async fn add(&self, url: &str) -> Result<DownloadInfo> {
        let session = self.session().await?;
        let opts = AddTorrentOptions { overwrite: true, ..Default::default() };
        let handle = match session.add_torrent(AddTorrent::from_url(url), Some(opts)).await? {
            AddTorrentResponse::Added(_, h) | AddTorrentResponse::AlreadyManaged(_, h) => h,
            AddTorrentResponse::ListOnly(_) => bail!("torrent was only listed, not added"),
        };
        Ok(info(&handle))
    }

    pub async fn list(&self) -> Vec<DownloadInfo> {
        let mut g = self.inner.lock().await;
        if let Some(s) = &g.session {
            let mut v = s.with_torrents(|it| it.map(|(_, t)| info(t)).collect::<Vec<_>>());
            v.sort_by(|a, b| a.name.cmp(&b.name));
            g.last = v.clone();
            v
        } else {
            g.last.clone()
        }
    }

    pub async fn pause(&self, info_hash: &str) -> Result<()> {
        let (s, h) = self.handle(info_hash).await?;
        s.pause(&h).await
    }

    pub async fn resume(&self, info_hash: &str) -> Result<()> {
        let (s, h) = self.handle(info_hash).await?;
        s.unpause(&h).await
    }

    /// Pause every torrent ("Stop all"). Returns how many were paused.
    pub async fn pause_all(&self) -> Result<usize> {
        let s = self.session().await?;
        let live: Vec<Arc<ManagedTorrent>> = s.with_torrents(|it| {
            it.filter(|(_, t)| !matches!(t.stats().state, TorrentStatsState::Paused | TorrentStatsState::Error))
                .map(|(_, t)| t.clone())
                .collect()
        });
        for t in &live {
            s.pause(t).await?;
        }
        Ok(live.len())
    }

    pub async fn resume_all(&self) -> Result<usize> {
        let s = self.session().await?;
        let paused: Vec<Arc<ManagedTorrent>> = s.with_torrents(|it| {
            it.filter(|(_, t)| matches!(t.stats().state, TorrentStatsState::Paused)).map(|(_, t)| t.clone()).collect()
        });
        for t in &paused {
            s.unpause(t).await?;
        }
        Ok(paused.len())
    }

    /// None while the session is down (starting, blocked by the VPN guard...).
    pub async fn session_info(&self) -> Option<SessionInfo> {
        let s = self.inner.lock().await.session.clone()?;
        let st = s.stats_snapshot();
        Some(SessionInfo {
            uptime_secs: st.uptime_seconds,
            uploaded_bytes: st.counters.uploaded_bytes,
            fetched_bytes: st.counters.fetched_bytes,
            peers: st.peers.live,
            down_speed: st.download_speed.as_bytes(),
            up_speed: st.upload_speed.as_bytes(),
        })
    }

    pub async fn remove(&self, info_hash: &str, delete_files: bool) -> Result<()> {
        let s = self.session().await?;
        s.delete(id_of(info_hash)?, delete_files).await?;
        self.inner.lock().await.last.retain(|d| d.info_hash != info_hash);
        Ok(())
    }

    /// Stop the session for good. Called from `Core::shutdown`.
    pub async fn shutdown(&self) {
        let mut g = self.inner.lock().await;
        if let Some(s) = g.session.take() {
            s.stop().await;
        }
        g.status = EngineStatus::Stopped;
    }

    async fn session(&self) -> Result<Arc<Session>> {
        let g = self.inner.lock().await;
        match (&g.session, &g.status) {
            (Some(s), _) => Ok(s.clone()),
            (None, EngineStatus::Blocked { reason }) => bail!("torrents are blocked: {reason}"),
            (None, EngineStatus::Failed { error }) => bail!("torrent engine failed: {error}"),
            (None, _) => bail!("torrent engine is not running yet"),
        }
    }

    async fn handle(&self, info_hash: &str) -> Result<(Arc<Session>, Arc<ManagedTorrent>)> {
        let s = self.session().await?;
        let h = s.get(id_of(info_hash)?).context("no such torrent")?;
        Ok((s, h))
    }

    async fn guard_loop(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = self.shutdown.cancelled() => break,
                _ = tick.tick() => self.guard_tick().await,
            }
        }
        self.shutdown().await;
    }

    async fn guard_tick(&self) {
        let mut g = self.inner.lock().await;
        if g.status == EngineStatus::Stopped {
            return;
        }
        let blocked = match &g.cfg.interface {
            Some(name) if !net::interface_up(name) => Some(format!("VPN interface \"{name}\" is down")),
            _ => None,
        };

        match (blocked, g.session.clone()) {
            (Some(reason), session) => {
                if let Some(s) = session {
                    tracing::warn!("{reason}; stopping torrent session");
                    g.session = None;
                    s.stop().await;
                }
                for d in &mut g.last {
                    d.state = DownloadState::Blocked;
                    d.down_speed = 0;
                    d.up_speed = 0;
                    d.eta_secs = None;
                }
                g.status = EngineStatus::Blocked { reason };
            }
            (None, None) => {
                if matches!(g.status, EngineStatus::Failed { .. }) {
                    return; // wait for reconfigure() instead of retrying every tick
                }
                match self.create_session(&g.cfg).await {
                    Ok((s, reset)) => {
                        g.session = Some(s);
                        g.status = EngineStatus::Running;
                        g.reset |= reset;
                    }
                    Err(e) => g.status = EngineStatus::Failed { error: format!("{e:#}") },
                }
            }
            // The seed ratio is enforced by Core on lifetime totals.
            (None, Some(_)) => g.status = EngineStatus::Running,
        }
    }

    /// The session, and whether its saved torrent list had to be set aside.
    async fn create_session(&self, cfg: &EngineConfig) -> Result<(Arc<Session>, bool)> {
        std::fs::create_dir_all(&cfg.download_dir)
            .with_context(|| format!("creating {}", cfg.download_dir.display()))?;
        std::fs::create_dir_all(&cfg.state_dir)?;
        let reset = set_aside_broken_session(&cfg.state_dir)?;

        let opts = SessionOptions {
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json { folder: Some(cfg.state_dir.clone()) }),
            dht: Some(DhtSessionConfig {
                persistence: Some(DhtPersistenceConfig {
                    config_filename: Some(cfg.state_dir.join("dht.json")),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            listen: Some(librqbit::ListenerOptions {
                // UPnP talks to the local router, which a VPN bypasses; skip it then.
                enable_upnp_port_forwarding: cfg.upnp && cfg.interface.is_none(),
                ..Default::default()
            }),
            cancellation_token: Some(self.shutdown.child_token()),
            ratelimits: LimitsConfig { download_bps: kib(cfg.download_kib), upload_bps: kib(cfg.upload_kib) },
            // librqbit can't bind sockets to a device on Windows; the guard covers it there.
            bind_device_name: if cfg!(windows) { None } else { cfg.interface.clone() },
            ..Default::default()
        };

        Ok((Session::new_with_opts(cfg.download_dir.clone(), opts).await?, reset))
    }
}

/// librqbit refuses to start on an unreadable session.json (e.g. one left
/// empty by a kill mid-write). Rename it so the session starts fresh; the
/// downloads are re-added from our own database. Returns whether it did.
fn set_aside_broken_session(state_dir: &Path) -> Result<bool> {
    let file = state_dir.join("session.json");
    let Ok(bytes) = std::fs::read(&file) else { return Ok(false) };
    if serde_json::from_slice::<serde_json::Value>(&bytes).is_ok() {
        return Ok(false);
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let aside = state_dir.join(format!("session.json.broken-{stamp}"));
    std::fs::rename(&file, &aside).with_context(|| format!("setting aside unreadable {}", file.display()))?;
    tracing::warn!("torrent session list was unreadable; moved it to {}", aside.display());
    Ok(true)
}

fn kib(v: u32) -> Option<NonZeroU32> {
    NonZeroU32::new(v.saturating_mul(1024))
}

fn id_of(info_hash: &str) -> Result<TorrentIdOrHash> {
    TorrentIdOrHash::try_from(info_hash).map_err(|e| anyhow!("bad info hash {info_hash}: {e}"))
}

fn info(t: &ManagedTorrent) -> DownloadInfo {
    let st = t.stats();
    let hash = t.info_hash().as_string();
    let state = match st.state {
        TorrentStatsState::Initializing { .. } => DownloadState::Initializing,
        TorrentStatsState::Live if st.finished => DownloadState::Seeding,
        TorrentStatsState::Live => DownloadState::Downloading,
        TorrentStatsState::Paused => DownloadState::Paused,
        TorrentStatsState::Error => DownloadState::Error,
    };
    let (down, up, fetched, peers) = st
        .live
        .as_ref()
        .map(|l| (l.download_speed.as_bytes(), l.upload_speed.as_bytes(), l.snapshot.fetched_bytes, l.snapshot.peer_stats.live))
        .unwrap_or((0, 0, 0, 0));
    let out = t.output_folder().to_path_buf();
    // Multi-file torrents already get their own sub-folder as output folder.
    let content = t
        .with_metadata(|m| match m.file_infos.as_slice() {
            [single] => out.join(&single.relative_filename),
            _ => out.clone(),
        })
        .unwrap_or_else(|_| out.clone());
    let remaining = st.total_bytes.saturating_sub(st.progress_bytes);
    let ratio = |a: u64, b: u64| if b > 0 { a as f64 / b as f64 } else { 0.0 };
    DownloadInfo {
        name: t.name().unwrap_or_else(|| hash.clone()),
        info_hash: hash,
        state,
        progress: if st.finished { 1.0 } else { ratio(st.progress_bytes, st.total_bytes) },
        total_bytes: st.total_bytes,
        done_bytes: st.progress_bytes,
        uploaded_bytes: st.uploaded_bytes,
        fetched_bytes: fetched,
        ratio: ratio(st.uploaded_bytes, st.total_bytes),
        peers,
        down_speed: down,
        up_speed: up,
        eta_secs: (down > 0 && remaining > 0).then(|| remaining / down),
        path: out.display().to_string(),
        content_path: content.display().to_string(),
        error: st.error,
    }
}
