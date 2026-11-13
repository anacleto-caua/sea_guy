//! Sync with the user's other devices over the local network (around): the
//! Watch later list with its saved releases, and each episode's watched flag
//! and position. Never video files, downloads, follows or settings.
//!
//! One around entry per title, keyed by its metadata id (`al:`, `tt:`,
//! `tmdb:`), since row ids differ per device; unmatched titles stay local.
//! A loop compares the database with the entries: pulled changes are merged
//! in, local changes are put. Watched on any device wins, the furthest
//! position wins; Watch later and saved releases follow the latest change,
//! and on a conflict the union is kept (nothing silently leaves the list).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use around::peers::PeerState;
use around::{DeviceId, Event, Grant, Node, SecretKind};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::{Mutex, Notify};
use tokio_util::sync::CancellationToken;

/// The app name around matches peers on.
pub const APP: &str = "sea_guy";
pub const COLLECTION: &str = "library";
const TICK: Duration = Duration::from_secs(5);
/// How often to retry reaching a paired device that isn't connected, and to
/// pull again from connected ones (a change made while a connection was
/// being set up is otherwise only seen with the next one).
const REDIAL: Duration = Duration::from_secs(30);
/// around's pairing codes expire after 2 minutes.
const CODE_LIFETIME: Duration = Duration::from_secs(120);

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// One title as it travels between devices.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Title {
    pub kind: String,
    pub title: String,
    pub year: Option<i64>,
    pub cover_url: Option<String>,
    pub total_episodes: Option<i64>,
    pub watchlist: bool,
    /// Saved releases by link.
    pub saved: BTreeMap<String, Saved>,
    /// `"<season>:<number>"` → progress. Only episodes with some progress;
    /// extras (season 0) are numbered per device, so they stay local.
    pub episodes: BTreeMap<String, Progress>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub title: String,
    pub size_bytes: Option<i64>,
    pub seeders: Option<i64>,
    pub indexer_name: String,
}

/// Whole seconds, so float noise never looks like a change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    #[serde(skip_serializing_if = "is_false")]
    pub w: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub p: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub d: Option<u32>,
}

impl Progress {
    /// Watched wins; otherwise the furthest position.
    pub fn combine(a: Progress, b: Progress) -> Progress {
        let w = a.w || b.w;
        Progress { w, p: if w { 0 } else { a.p.max(b.p) }, d: a.d.max(b.d) }
    }
}

impl Title {
    fn is_empty(&self) -> bool {
        !self.watchlist && self.saved.is_empty() && self.episodes.is_empty()
    }
}

/// Merges a pulled version into the local one. `base` is what both looked
/// like after the last sync: what changed locally since then is kept, the
/// rest follows `remote`. Without a base (first sync, or a conflict) Watch
/// later and saved releases are the union. Progress always combines.
pub fn merge(local: Option<&Title>, remote: &Title, base: Option<&Title>) -> Title {
    let Some(local) = local else { return remote.clone() };
    let mut out = local.clone();
    match base {
        Some(b) => {
            out.watchlist = if local.watchlist != b.watchlist { local.watchlist } else { remote.watchlist };
            let mut saved = remote.saved.clone();
            for (k, v) in &local.saved {
                if !b.saved.contains_key(k) {
                    saved.insert(k.clone(), v.clone());
                }
            }
            for k in b.saved.keys().filter(|k| !local.saved.contains_key(*k)) {
                saved.remove(k);
            }
            out.saved = saved;
        }
        None => {
            out.watchlist = local.watchlist || remote.watchlist;
            for (k, v) in &remote.saved {
                out.saved.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
    }
    for (k, r) in &remote.episodes {
        let l = out.episodes.get(k).copied().unwrap_or_default();
        out.episodes.insert(k.clone(), Progress::combine(l, *r));
    }
    out
}

/// Which id column a key names.
fn parse_key(key: &str) -> Option<(&'static str, i64)> {
    let (col, id) = if let Some(id) = key.strip_prefix("al:") {
        ("anilist_id", id)
    } else if let Some(id) = key.strip_prefix("tt:") {
        ("imdb_id", id)
    } else if let Some(id) = key.strip_prefix("tmdb:") {
        ("tmdb_id", id)
    } else {
        return None;
    };
    Some((col, id.parse().ok()?))
}

fn key_of(anilist: Option<i64>, imdb: Option<i64>, tmdb: Option<i64>) -> Option<String> {
    anilist
        .map(|i| format!("al:{i}"))
        .or_else(|| imdb.map(|i| format!("tt:{i}")))
        .or_else(|| tmdb.map(|i| format!("tmdb:{i}")))
}

/// Every matched title in the database (or just `only`), as it would be
/// synced, by key.
pub async fn snapshot(db: &SqlitePool, only: Option<i64>) -> Result<HashMap<String, (i64, Title)>> {
    type MediaRow = (i64, String, String, Option<i64>, Option<i64>, Option<i64>, Option<i64>, Option<String>, Option<i64>, bool);
    let media: Vec<MediaRow> = sqlx::query_as(
        "SELECT id, kind, title, year, anilist_id, imdb_id, tmdb_id, cover_url, total_episodes, watchlist FROM media
         WHERE (anilist_id IS NOT NULL OR imdb_id IS NOT NULL OR tmdb_id IS NOT NULL) AND (?1 IS NULL OR id = ?1)",
    )
    .bind(only)
    .fetch_all(db)
    .await?;
    let mut by_id: HashMap<i64, (String, Title)> = HashMap::new();
    for (id, kind, title, year, al, tt, tmdb, cover_url, total_episodes, watchlist) in media {
        let Some(key) = key_of(al, tt, tmdb) else { continue };
        let t = Title { kind, title, year, cover_url, total_episodes, watchlist, ..Default::default() };
        by_id.insert(id, (key, t));
    }

    let eps: Vec<(i64, i64, i64, bool, f64, Option<f64>)> = sqlx::query_as(
        "SELECT media_id, season, number, watched, position_s, duration_s FROM episodes
         WHERE season IS NOT NULL AND season != 0 AND (watched = 1 OR position_s >= 1) AND (?1 IS NULL OR media_id = ?1)",
    )
    .bind(only)
    .fetch_all(db)
    .await?;
    for (media_id, season, number, watched, pos, dur) in eps {
        if let Some((_, t)) = by_id.get_mut(&media_id) {
            let p = Progress { w: watched, p: if watched { 0 } else { pos as u32 }, d: dur.map(|d| d as u32) };
            t.episodes.insert(format!("{season}:{number}"), p);
        }
    }

    type SavedRow = (i64, String, String, Option<i64>, Option<i64>, String);
    let saved: Vec<SavedRow> = sqlx::query_as(
        "SELECT media_id, title, link, size_bytes, seeders, indexer_name FROM saved_releases
         WHERE media_id IS NOT NULL AND (?1 IS NULL OR media_id = ?1)",
    )
    .bind(only)
    .fetch_all(db)
    .await?;
    for (media_id, title, link, size_bytes, seeders, indexer_name) in saved {
        if let Some((_, t)) = by_id.get_mut(&media_id) {
            t.saved.insert(link, Saved { title, size_bytes, seeders, indexer_name });
        }
    }
    Ok(by_id.into_iter().map(|(id, (k, t))| (k, (id, t))).collect())
}

/// Writes a merged title into the database, creating the row if this device
/// has never seen the title (hidden from the Library unless it's listed).
pub async fn apply(db: &SqlitePool, key: &str, media_id: Option<i64>, t: &Title) -> Result<i64> {
    let mut tx = db.begin().await?;
    let media_id = match media_id {
        Some(id) => id,
        None => {
            let (col, ext) = parse_key(key).with_context(|| format!("bad sync key {key}"))?;
            let kind = if ["anime", "series", "movie"].contains(&t.kind.as_str()) { t.kind.as_str() } else { "anime" };
            sqlx::query(&format!(
                "INSERT INTO media (kind, title, year, {col}, cover_url, total_episodes) VALUES (?, ?, ?, ?, ?, ?)"
            ))
            .bind(kind)
            .bind(&t.title)
            .bind(t.year)
            .bind(ext)
            .bind(&t.cover_url)
            .bind(t.total_episodes)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid()
        }
    };
    sqlx::query("UPDATE media SET watchlist = ? WHERE id = ?").bind(t.watchlist).bind(media_id).execute(&mut *tx).await?;

    let links: Vec<String> = sqlx::query_scalar("SELECT link FROM saved_releases WHERE media_id = ?")
        .bind(media_id)
        .fetch_all(&mut *tx)
        .await?;
    for link in links.iter().filter(|l| !t.saved.contains_key(*l)) {
        sqlx::query("DELETE FROM saved_releases WHERE link = ?").bind(link).execute(&mut *tx).await?;
    }
    for (link, s) in t.saved.iter().filter(|(l, _)| !links.contains(l)) {
        sqlx::query(
            "INSERT INTO saved_releases (media_id, title, link, size_bytes, seeders, indexer_name) VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(link) DO NOTHING",
        )
        .bind(media_id)
        .bind(&s.title)
        .bind(link)
        .bind(s.size_bytes)
        .bind(s.seeders)
        .bind(&s.indexer_name)
        .execute(&mut *tx)
        .await?;
    }

    for (k, p) in &t.episodes {
        let Some((season, number)) = k.split_once(':').and_then(|(s, n)| Some((s.parse::<i64>().ok()?, n.parse::<i64>().ok()?)))
        else {
            continue;
        };
        if season == 0 {
            continue;
        }
        let existing: Option<i64> =
            sqlx::query_scalar("SELECT id FROM episodes WHERE media_id = ? AND season = ? AND number = ?")
                .bind(media_id)
                .bind(season)
                .bind(number)
                .fetch_optional(&mut *tx)
                .await?;
        match existing {
            // A rewatch in progress here keeps its position; SET reads the old row.
            Some(id) => sqlx::query(
                "UPDATE episodes SET position_s = CASE WHEN watched = 1 THEN position_s WHEN ? THEN 0
                                                       ELSE MAX(position_s, ?) END,
                                     watched = MAX(watched, ?), duration_s = COALESCE(duration_s, ?) WHERE id = ?",
            )
            .bind(p.w)
            .bind(f64::from(p.p))
            .bind(p.w)
            .bind(p.d.map(f64::from))
            .bind(id)
            .execute(&mut *tx)
            .await?,
            None => sqlx::query(
                "INSERT INTO episodes (media_id, season, number, watched, position_s, duration_s) VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(media_id)
            .bind(season)
            .bind(number)
            .bind(p.w)
            .bind(f64::from(p.p))
            .bind(p.d.map(f64::from))
            .execute(&mut *tx)
            .await?,
        };
    }
    tx.commit().await?;
    Ok(media_id)
}

async fn load_bases(db: &SqlitePool) -> Result<HashMap<String, Title>> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, meta FROM sync_base").fetch_all(db).await?;
    Ok(rows.into_iter().filter_map(|(k, m)| Some((k, serde_json::from_str(&m).ok()?))).collect())
}

async fn save_base(db: &SqlitePool, key: &str, t: &Title) -> Result<()> {
    sqlx::query("INSERT INTO sync_base (key, meta) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET meta = excluded.meta")
        .bind(key)
        .bind(serde_json::to_string(t)?)
        .execute(db)
        .await?;
    Ok(())
}

/// One pass: merge what was pulled, then put what changed here.
pub async fn reconcile(db: &SqlitePool, node: &Node) -> Result<()> {
    let mut local = snapshot(db, None).await?;
    let mut bases = load_bases(db).await?;

    for entry in node.list(COLLECTION) {
        if entry.deleted {
            continue;
        }
        let key = entry.id.clone();
        let (remote, conflict) = match (&entry.theirs, entry.conflict) {
            (Some(theirs), true) => (theirs.meta.clone(), true),
            _ => (entry.meta.clone(), false),
        };
        let remote: Title = match serde_json::from_value(remote) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("sync: skipping {key}: {e}");
                continue;
            }
        };
        let base = bases.get(&key);
        if !conflict && base == Some(&remote) {
            continue; // nothing new from the other side
        }
        let here = local.get(&key);
        let merged = merge(here.map(|(_, t)| t), &remote, if conflict { None } else { base });
        let media_id = apply(db, &key, here.map(|(id, _)| *id), &merged).await?;
        // Read back: what the database really holds is what gets synced.
        let now = snapshot_one(db, media_id).await?.unwrap_or(merged);
        if conflict {
            node.resolve(COLLECTION, &key, false, serde_json::to_value(&now)?, None).await?;
        } else if now != remote {
            node.put(COLLECTION, &key, serde_json::to_value(&now)?)?;
        }
        save_base(db, &key, &now).await?;
        bases.insert(key.clone(), now.clone());
        local.insert(key, (media_id, now));
    }

    for (key, (_, t)) in local {
        let known = node.get(COLLECTION, &key).is_some();
        if bases.get(&key) == Some(&t) || (!known && t.is_empty()) {
            continue;
        }
        node.put(COLLECTION, &key, serde_json::to_value(&t)?)?;
        save_base(db, &key, &t).await?;
    }
    Ok(())
}

async fn snapshot_one(db: &SqlitePool, media_id: i64) -> Result<Option<Title>> {
    Ok(snapshot(db, Some(media_id)).await?.into_values().next().map(|(_, t)| t))
}

/// A paired (or banned) device, for the Settings page.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    /// "paired" or "banned".
    pub state: String,
    pub online: bool,
}

/// A device nearby showing a pairing code.
#[derive(Debug, Clone, Serialize)]
pub struct PairingHost {
    pub id: String,
    pub name: String,
    pub addr: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DevicesView {
    pub enabled: bool,
    pub id: Option<String>,
    pub name: Option<String>,
    /// The code this device is showing, while it's valid.
    pub code: Option<String>,
    pub devices: Vec<DeviceView>,
    pub hosts: Vec<PairingHost>,
}

impl DevicesView {
    pub fn off() -> Self {
        DevicesView { enabled: false, id: None, name: None, code: None, devices: vec![], hosts: vec![] }
    }
}

/// The running sync: an around node plus the loop that keeps the database
/// and its entries in step. Stops with [`DeviceSync::stop`] or the parent token.
pub struct DeviceSync {
    node: Node,
    db: SqlitePool,
    name: String,
    online: Arc<StdMutex<HashSet<DeviceId>>>,
    hosting: Arc<StdMutex<Option<(String, Instant)>>>,
    wake: Arc<Notify>,
    cancel: CancellationToken,
}

impl DeviceSync {
    /// `lock` is Core's library lock, held while the database is written.
    pub async fn start(db: SqlitePool, lock: Arc<Mutex<()>>, cfg: around::Config, parent: &CancellationToken) -> Result<Self> {
        let name = cfg.name.clone();
        let node = Node::start(cfg).await?;
        node.create_collection(COLLECTION, Grant::Paired)?;
        let s = DeviceSync {
            node,
            db,
            name,
            online: Default::default(),
            hosting: Default::default(),
            wake: Arc::new(Notify::new()),
            cancel: parent.child_token(),
        };
        s.spawn_loop(lock);
        Ok(s)
    }

    fn spawn_loop(&self, lock: Arc<Mutex<()>>) {
        let (node, db, online, hosting, wake, token) = (
            self.node.clone(),
            self.db.clone(),
            self.online.clone(),
            self.hosting.clone(),
            self.wake.clone(),
            self.cancel.clone(),
        );
        let mut events = node.events();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(TICK);
            let mut last_dial: Option<Instant> = None;
            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tick.tick() => {}
                    _ = wake.notified() => {}
                    ev = events.recv() => match ev {
                        Ok(Event::PeerOnline { peer }) => { online.lock().unwrap().insert(peer); continue }
                        Ok(Event::PeerOffline { peer }) => { online.lock().unwrap().remove(&peer); continue }
                        Ok(Event::Paired { .. }) => { *hosting.lock().unwrap() = None; }
                        Ok(Event::Entry { .. }) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Ok(_) => continue,
                        Err(_) => break,
                    },
                }
                remember_addresses(&db, &node).await;
                if last_dial.is_none_or(|t| t.elapsed() >= REDIAL) {
                    last_dial = Some(Instant::now());
                    redial(&db, &node, &online).await;
                }
                let _guard = lock.lock().await;
                if let Err(e) = reconcile(&db, &node).await {
                    tracing::warn!("device sync: {e:#}");
                }
            }
            node.shutdown();
        });
    }

    pub fn node(&self) -> &Node {
        &self.node
    }

    /// Run a pass now instead of at the next tick.
    pub fn changed(&self) {
        self.wake.notify_one();
    }

    pub fn stop(&self) {
        self.cancel.cancel();
        self.node.shutdown();
    }

    pub fn view(&self) -> DevicesView {
        let online = self.online.lock().unwrap().clone();
        let devices = self
            .node
            .peers()
            .into_iter()
            .filter(|p| p.state != PeerState::Temporary)
            .map(|p| DeviceView {
                id: p.id.as_str().to_owned(),
                name: p.name,
                state: if p.state == PeerState::Banned { "banned" } else { "paired" }.to_owned(),
                online: online.contains(&p.id),
            })
            .collect();
        let hosts = self
            .node
            .pairing_hosts()
            .into_iter()
            .filter(|s| s.beacon.app == APP && s.beacon.id != *self.node.id())
            .map(|s| PairingHost {
                id: s.beacon.id.as_str().to_owned(),
                name: s.beacon.name.clone(),
                addr: SocketAddr::new(s.addr, s.beacon.port).to_string(),
            })
            .collect();
        let code = self.hosting.lock().unwrap().as_ref().filter(|(_, at)| at.elapsed() < CODE_LIFETIME).map(|(c, _)| c.clone());
        DevicesView {
            enabled: true,
            id: Some(self.node.id().as_str().to_owned()),
            name: Some(self.name.clone()),
            code,
            devices,
            hosts,
        }
    }

    /// Show a 4-digit code for another device to type.
    pub fn show_code(&self) -> Result<String> {
        let code = self.node.host_pairing(SecretKind::Code)?.code.context("no code")?;
        *self.hosting.lock().unwrap() = Some((code.clone(), Instant::now()));
        Ok(code)
    }

    pub fn cancel_code(&self) -> Result<()> {
        *self.hosting.lock().unwrap() = None;
        Ok(self.node.end_hosting()?)
    }

    /// Pair with a device showing a code. `host` is a device id from
    /// [`DevicesView::hosts`] or an address (`192.168.1.5` or `ip:port`) for
    /// when beacons don't get through. Returns the device's name.
    pub async fn join(&self, host: &str, code: &str) -> Result<String> {
        let host = host.trim();
        let addr = match self.node.pairing_hosts().into_iter().find(|s| s.beacon.id.as_str() == host) {
            Some(s) => SocketAddr::new(s.addr, s.beacon.port),
            None => host
                .parse::<SocketAddr>()
                .or_else(|_| host.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, around::DEFAULT_PORT)))
                .map_err(|_| anyhow::anyhow!("that device isn't showing a code any more"))?,
        };
        let j = self.node.join_code(addr, code.trim()).await?;
        save_addr(&self.db, &j.peer, addr).await?;
        self.node.follow(&j.peer);
        Ok(j.name)
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        Ok(self.node.forget(&DeviceId::parse(id)?)?)
    }

    pub fn ban(&self, id: &str) -> Result<()> {
        Ok(self.node.ban(&DeviceId::parse(id)?)?)
    }

    /// Pull from every paired device we can reach now; returns how many
    /// titles changed.
    pub async fn sync_now(&self) -> Result<usize> {
        remember_addresses(&self.db, &self.node).await;
        let addrs = load_addrs(&self.db).await;
        let mut n = 0;
        let mut errors = Vec::new();
        for p in self.node.peers().into_iter().filter(|p| p.state == PeerState::Paired) {
            if let Some(a) = addrs.get(&p.id) {
                self.node.set_address(&p.id, *a);
            }
            match self.node.sync(&p.id).await {
                Ok(k) => {
                    n += k;
                    self.node.follow(&p.id);
                }
                Err(e) => errors.push(format!("{}: {e}", p.name)),
            }
        }
        self.changed();
        anyhow::ensure!(errors.is_empty() || n > 0, "{}", errors.join("; "));
        Ok(n)
    }
}

impl Drop for DeviceSync {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn save_addr(db: &SqlitePool, id: &DeviceId, addr: SocketAddr) -> Result<()> {
    sqlx::query("INSERT INTO sync_peers (id, addr) VALUES (?, ?) ON CONFLICT(id) DO UPDATE SET addr = excluded.addr")
        .bind(id.as_str())
        .bind(addr.to_string())
        .execute(db)
        .await?;
    Ok(())
}

async fn load_addrs(db: &SqlitePool) -> HashMap<DeviceId, SocketAddr> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, addr FROM sync_peers").fetch_all(db).await.unwrap_or_default();
    rows.into_iter().filter_map(|(i, a)| Some((DeviceId::parse(&i).ok()?, a.parse().ok()?))).collect()
}

/// Paired devices heard on the network: keep their latest address.
async fn remember_addresses(db: &SqlitePool, node: &Node) {
    let paired: HashSet<DeviceId> =
        node.peers().into_iter().filter(|p| p.state == PeerState::Paired).map(|p| p.id).collect();
    for s in node.nearby().into_iter().filter(|s| paired.contains(&s.beacon.id)) {
        if let Err(e) = save_addr(db, &s.beacon.id, SocketAddr::new(s.addr, s.beacon.port)).await {
            tracing::warn!("device sync: saving address: {e:#}");
        }
    }
}

/// Pull again from connected devices; reach paired devices whose beacons
/// we don't hear at their last address.
async fn redial(db: &SqlitePool, node: &Node, online: &StdMutex<HashSet<DeviceId>>) {
    let addrs = load_addrs(db).await;
    let heard: HashSet<DeviceId> = node.nearby().into_iter().map(|s| s.beacon.id).collect();
    for p in node.peers().into_iter().filter(|p| p.state == PeerState::Paired) {
        if online.lock().unwrap().contains(&p.id) {
            let node = node.clone();
            tokio::spawn(async move {
                if let Err(e) = node.sync(&p.id).await {
                    tracing::debug!("device sync: pulling from {}: {e}", p.name);
                }
            });
            continue;
        }
        if heard.contains(&p.id) {
            continue;
        }
        if let Some(a) = addrs.get(&p.id) {
            node.set_address(&p.id, *a);
            node.follow(&p.id);
        }
    }
}

/// This machine's name, for other devices' lists.
pub fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| if cfg!(target_os = "android") { "Phone".into() } else { "sea_guy".into() })
}
