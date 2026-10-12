//! Playback through external mpv, driven over its JSON IPC.
//!
//! mpv is started as a child of sea_guy (killed when the app exits, like
//! everything else), told the preferred audio/subtitle languages, and
//! watched for position so we can resume and mark episodes watched. Once a
//! file loads, we pick its subtitle tracks ourselves ([`pick_subs`]): mpv's
//! `--slang` alone happily starts on a "Signs & Songs" track.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, Mutex};
use tokio_util::sync::CancellationToken;

/// Fraction of the duration after which an episode counts as watched.
pub const WATCHED_AT: f64 = 0.9;
const PROGRESS_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub struct PlayRequest {
    /// File path or any URL mpv understands.
    pub target: String,
    pub title: String,
    pub start_s: f64,
    pub audio_langs: Vec<String>,
    pub sub_langs: Vec<String>,
    /// Show a separate "Signs & Songs" track over the dialogue one.
    pub signs_overlay: bool,
    /// Passed through verbatim (tests use `--vo=null`).
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlayerEvent {
    Progress { position_s: f64, duration_s: Option<f64> },
    Ended { position_s: f64, duration_s: Option<f64>, watched: bool },
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct NowPlaying {
    pub title: String,
    pub position_s: f64,
    pub duration_s: Option<f64>,
    pub episode_id: Option<i64>,
    pub media_id: Option<i64>,
    /// The subtitle tracks we picked, e.g. "eng · Full Subtitles + eng · Signs & Songs".
    pub subtitles: Option<String>,
}

struct Running {
    stop: CancellationToken,
    status: Arc<std::sync::Mutex<NowPlaying>>,
}

static NEXT_IPC: AtomicU64 = AtomicU64::new(0);

pub struct Player {
    ipc_dir: PathBuf,
    shutdown: CancellationToken,
    current: Mutex<Option<Running>>,
}

impl Player {
    pub fn new(ipc_dir: PathBuf, shutdown: CancellationToken) -> Self {
        Self { ipc_dir, shutdown, current: Mutex::new(None) }
    }

    /// Start mpv, replacing whatever is playing. Events arrive on the
    /// returned channel; it closes after `Ended`.
    pub async fn play(
        &self,
        mpv: &Path,
        req: PlayRequest,
        episode_id: Option<i64>,
        media_id: Option<i64>,
    ) -> Result<mpsc::Receiver<PlayerEvent>> {
        self.stop().await;

        // Process-wide so two Player instances never share a pipe name.
        let n = NEXT_IPC.fetch_add(1, Ordering::Relaxed);
        let ipc = ipc_path(&self.ipc_dir, n);
        #[cfg(unix)]
        {
            std::fs::create_dir_all(&self.ipc_dir)?;
            let _ = std::fs::remove_file(&ipc);
        }

        let child = Command::new(mpv)
            .args(mpv_args(&req, &ipc))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting {}", mpv.display()))?;

        let stop = self.shutdown.child_token();
        let status = Arc::new(std::sync::Mutex::new(NowPlaying {
            title: req.title.clone(),
            position_s: req.start_s,
            duration_s: None,
            episode_id,
            media_id,
            subtitles: None,
        }));
        let (tx, rx) = mpsc::channel(16);
        let prefs = SubPrefs { langs: req.sub_langs.clone(), signs_overlay: req.signs_overlay };
        tokio::spawn(watch(child, ipc, stop.clone(), status.clone(), tx, req.start_s, prefs));
        *self.current.lock().await = Some(Running { stop, status });
        Ok(rx)
    }

    pub async fn now_playing(&self) -> Option<NowPlaying> {
        let mut g = self.current.lock().await;
        match &*g {
            Some(r) if !r.stop.is_cancelled() => Some(r.status.lock().unwrap().clone()),
            _ => {
                *g = None;
                None
            }
        }
    }

    /// Close mpv if it's open.
    pub async fn stop(&self) {
        if let Some(r) = self.current.lock().await.take() {
            r.stop.cancel();
        }
    }
}

fn ipc_path(dir: &Path, n: u64) -> String {
    #[cfg(windows)]
    {
        let _ = dir;
        format!(r"\\.\pipe\sea_guy_mpv_{}_{n}", std::process::id())
    }
    #[cfg(not(windows))]
    {
        dir.join(format!("mpv_{}_{n}.sock", std::process::id())).to_string_lossy().into_owned()
    }
}

pub fn mpv_args(req: &PlayRequest, ipc: &str) -> Vec<String> {
    let mut a = vec![
        "--force-window=immediate".to_string(),
        format!("--input-ipc-server={ipc}"),
        format!("--title={}", req.title),
        // Pick up "<name>.ass" / "<name>.mka" style external tracks.
        "--sub-auto=fuzzy".into(),
        "--audio-file-auto=fuzzy".into(),
        "--save-position-on-quit=no".into(),
    ];
    if !req.audio_langs.is_empty() {
        a.push(format!("--alang={}", req.audio_langs.join(",")));
    }
    if !req.sub_langs.is_empty() {
        a.push(format!("--slang={}", req.sub_langs.join(",")));
    }
    if req.start_s > 5.0 {
        a.push(format!("--start={:.1}", req.start_s));
    }
    // Fansub releases often ship a Fonts/ folder next to the video for .ass styling.
    if let Some(dir) = Path::new(&req.target).parent() {
        if let Some(fonts) = ["Fonts", "fonts", "Attachments"].iter().map(|f| dir.join(f)).find(|p| p.is_dir()) {
            a.push(format!("--sub-fonts-dir={}", fonts.display()));
        }
    }
    a.extend(req.extra_args.iter().cloned());
    a.push("--".into());
    a.push(req.target.clone());
    a
}

async fn watch(
    mut child: Child,
    ipc: String,
    stop: CancellationToken,
    status: Arc<std::sync::Mutex<NowPlaying>>,
    tx: mpsc::Sender<PlayerEvent>,
    start_s: f64,
    prefs: SubPrefs,
) {
    let (mut pos, mut dur, mut eof) = (start_s, None::<f64>, false);

    match connect(&ipc, &mut child, &stop).await {
        Ok(stream) => {
            let (r, mut w) = tokio::io::split(stream);
            let init = concat!(
                r#"{"command":["observe_property",1,"time-pos"]}"#, "\n",
                r#"{"command":["observe_property",2,"duration"]}"#, "\n",
                // A local file can finish loading before we connect, so its
                // file-loaded event is gone: ask now as well.
                r#"{"command":["get_property","track-list"],"request_id":7}"#, "\n",
            );
            let _ = w.write_all(init.as_bytes()).await;
            let mut lines = BufReader::new(r).lines();
            let mut last_sent = Instant::now();
            loop {
                tokio::select! {
                    _ = stop.cancelled() => {
                        let _ = w.write_all(b"{\"command\":[\"quit\"]}\n").await;
                        break;
                    }
                    line = lines.next_line() => {
                        let Ok(Some(line)) = line else { break };
                        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                        if v["request_id"].as_i64() == Some(TRACK_LIST_REQUEST) {
                            let tracks: Vec<SubTrack> = serde_json::from_value(v["data"].clone()).unwrap_or_default();
                            if let Some(c) = pick_subs(&tracks, &prefs.langs, prefs.signs_overlay) {
                                let _ = w.write_all(c.commands().as_bytes()).await;
                                status.lock().unwrap().subtitles = Some(c.describe(&tracks));
                            }
                            continue;
                        }
                        match (v["event"].as_str(), v["name"].as_str()) {
                            (Some("property-change"), Some("time-pos")) => {
                                if let Some(p) = v["data"].as_f64() { pos = p; }
                            }
                            (Some("property-change"), Some("duration")) => {
                                if let Some(d) = v["data"].as_f64() { dur = Some(d); }
                            }
                            (Some("end-file"), _) => eof |= v["reason"].as_str() == Some("eof"),
                            (Some("file-loaded"), _) => {
                                let ask = json!({ "command": ["get_property", "track-list"], "request_id": TRACK_LIST_REQUEST });
                                let _ = w.write_all(format!("{ask}\n").as_bytes()).await;
                                continue;
                            }
                            _ => continue,
                        }
                        {
                            let mut s = status.lock().unwrap();
                            s.position_s = pos;
                            s.duration_s = dur;
                        }
                        if last_sent.elapsed() >= PROGRESS_EVERY {
                            last_sent = Instant::now();
                            let _ = tx.try_send(PlayerEvent::Progress { position_s: pos, duration_s: dur });
                        }
                    }
                }
            }
        }
        Err(e) => tracing::warn!("mpv IPC unavailable: {e:#}"),
    }

    // Give mpv a moment to quit on its own, then make sure it's gone.
    if tokio::time::timeout(Duration::from_secs(3), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    stop.cancel();
    #[cfg(unix)]
    let _ = std::fs::remove_file(&ipc);

    let watched = eof || dur.is_some_and(|d| d > 0.0 && pos / d >= WATCHED_AT);
    let _ = tx.send(PlayerEvent::Ended { position_s: pos, duration_s: dur, watched }).await;
}

/// Also spelled out in `watch`'s init commands.
const TRACK_LIST_REQUEST: i64 = 7;

struct SubPrefs {
    langs: Vec<String>,
    signs_overlay: bool,
}

/// A track from mpv's `track-list` property (only the fields we use).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SubTrack {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub lang: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
    pub default: bool,
    #[serde(rename = "hearing-impaired")]
    pub hearing_impaired: bool,
    #[serde(rename = "external-filename")]
    pub external_filename: Option<String>,
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}
re!(FULL, r"(?i)\bfull\b|\bdialog(ue)?s?\b");
re!(SIGNS, r"(?i)\bsigns?\b|\bsongs?\b|\bforced\b|\bs ?& ?s\b");
re!(SDH, r"(?i)\bsdh\b|\bcc\b|hearing.impaired");
re!(INCL_SIGNS, r"(?i)(\bincl\w*\.?|\+|\bwith\b|w/)\s*signs");

impl SubTrack {
    fn file_name(&self) -> Option<String> {
        let f = self.external_filename.as_deref()?;
        Some(Path::new(f).file_name()?.to_string_lossy().into_owned())
    }

    /// Title plus an external file's name: where "Signs", "SDH" show up.
    fn text(&self) -> String {
        format!("{} {}", self.title.as_deref().unwrap_or(""), self.file_name().unwrap_or_default())
    }

    /// Signs & Songs / forced: only on-screen text and lyrics, no dialogue.
    pub(crate) fn is_signs(&self) -> bool {
        let t = self.text();
        !FULL.is_match(&t) && (self.forced || SIGNS.is_match(&t))
    }

    fn is_sdh(&self) -> bool {
        self.hearing_impaired || SDH.is_match(&self.text())
    }

    fn describe(&self) -> String {
        [self.lang.clone(), self.title.clone().or_else(|| self.file_name())]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// Which subtitle tracks to show: `main` for dialogue, `secondary` for a
/// separate Signs & Songs track drawn on top.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SubChoice {
    pub main: Option<i64>,
    pub secondary: Option<i64>,
}

impl SubChoice {
    fn commands(&self) -> String {
        let id = |t: Option<i64>| t.map_or(json!("no"), |i| json!(i));
        let mut out = format!("{}\n", json!({ "command": ["set_property", "sid", id(self.main)] }));
        if self.secondary.is_some() {
            // Keep the signs' own styling and placement (mpv strips it by default).
            out += &format!("{}\n", json!({ "command": ["set_property", "secondary-sub-ass-override", "no"] }));
            out += &format!("{}\n", json!({ "command": ["set_property", "secondary-sid", id(self.secondary)] }));
        }
        out
    }

    fn describe(&self, tracks: &[SubTrack]) -> String {
        let name = |id: Option<i64>| {
            id.and_then(|i| tracks.iter().find(|t| t.id == i && t.kind == "sub")).map(SubTrack::describe)
        };
        [name(self.main), name(self.secondary)].into_iter().flatten().collect::<Vec<_>>().join(" + ")
    }
}

/// mpv reports "en", "eng", "pt-BR"...; settings use ISO 639-2.
pub(crate) fn lang_key(l: &str) -> String {
    let k = crate::subs::iso_lang(l);
    match k.as_str() {
        "fra" => "fre",
        "deu" => "ger",
        "zho" => "chi",
        "nld" => "dut",
        "pob" => "por",
        other => other,
    }
    .to_string()
}

/// Pick subtitle tracks for the preferred languages (in order). Dialogue
/// beats Signs & Songs in any language, then the language order decides,
/// then non-SDH, then the release's default flag. Untagged tracks rank after
/// the listed languages. None = nothing to decide (no languages set, or no
/// track in them): mpv's own choice stands.
pub fn pick_subs(tracks: &[SubTrack], langs: &[String], signs_overlay: bool) -> Option<SubChoice> {
    if langs.is_empty() {
        return None;
    }
    let prefs: Vec<String> = langs.iter().map(|l| lang_key(l)).collect();
    let rank = |t: &SubTrack| match t.lang.as_deref().filter(|l| !l.is_empty() && *l != "und") {
        None => Some(prefs.len()),
        Some(l) => prefs.iter().position(|p| *p == lang_key(l)),
    };
    let subs: Vec<(&SubTrack, usize)> =
        tracks.iter().filter(|t| t.kind == "sub").filter_map(|t| rank(t).map(|r| (t, r))).collect();
    let (main, main_rank) = *subs.iter().min_by_key(|(t, r)| (t.is_signs(), *r, t.is_sdh(), !t.default, t.id))?;

    // "Full (incl. Signs)" already has them; a second copy would double up.
    // Signs go with dialogue of the same language; untagged ones go with anything.
    let untagged = prefs.len();
    let secondary = if signs_overlay && !main.is_signs() && !INCL_SIGNS.is_match(&main.text()) {
        subs.iter()
            .filter(|(t, r)| t.is_signs() && (*r == main_rank || *r == untagged || main_rank == untagged))
            .min_by_key(|(t, _)| t.id)
            .map(|(t, _)| t.id)
    } else {
        None
    };
    Some(SubChoice { main: Some(main.id), secondary })
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// mpv creates the IPC endpoint a moment after starting; retry until it does.
async fn connect(ipc: &str, child: &mut Child, stop: &CancellationToken) -> Result<Box<dyn Stream>> {
    for _ in 0..100 {
        if stop.is_cancelled() {
            bail!("stopped");
        }
        if let Ok(Some(status)) = child.try_wait() {
            bail!("mpv exited early ({status})");
        }
        #[cfg(windows)]
        let attempt = tokio::net::windows::named_pipe::ClientOptions::new()
            .open(ipc)
            .map(|p| Box::new(p) as Box<dyn Stream>);
        #[cfg(not(windows))]
        let attempt = tokio::net::UnixStream::connect(ipc).await.map(|s| Box::new(s) as Box<dyn Stream>);
        if let Ok(s) = attempt {
            return Ok(s);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    bail!("timed out connecting to mpv at {ipc}")
}

/// Configured path, then PATH, then common install locations.
pub fn find_mpv(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = configured.map(str::trim).filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let exe = if cfg!(windows) { "mpv.exe" } else { "mpv" };
    let mut candidates: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).map(|d| d.join(exe)).collect())
        .unwrap_or_default();
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        candidates.push(home.join("scoop/apps/mpv/current").join(exe));
    }
    if cfg!(windows) {
        candidates.push(PathBuf::from(r"C:\Program Files\mpv\mpv.exe"));
    } else {
        candidates.extend(["/usr/bin/mpv", "/usr/local/bin/mpv", "/opt/homebrew/bin/mpv"].map(PathBuf::from));
    }
    candidates.into_iter().find(|p| p.is_file())
}
