//! External subtitles from OpenSubtitles.com (REST API v1, free API key).
//! Downloaded files are saved next to the video as `<stem>.<lang>.srt`, which
//! mpv picks up automatically and selects via `--slang`.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::http::Http;

const API: &str = "https://api.opensubtitles.com/api/v1";
const UA: &str = concat!("sea_guy v", env!("CARGO_PKG_VERSION"));
const INTERVAL: Duration = Duration::from_millis(1100);
const SEARCH_TTL: Duration = Duration::from_secs(6 * 3600);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubtitleHit {
    pub file_id: i64,
    /// OpenSubtitles code ("en", "pt-BR").
    pub language: String,
    pub release: String,
    pub file_name: Option<String>,
    pub downloads: u64,
    pub hearing_impaired: bool,
    pub machine_translated: bool,
    pub trusted: bool,
    /// Hash matched our exact file: timing will fit.
    pub hash_match: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SubQuery {
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub moviehash: Option<String>,
    /// ISO 639-2 codes from Settings ("eng", "por").
    pub langs: Vec<String>,
    /// IMDb id without "tt": the movie, or the series when `episode` is set.
    /// Replaces the title text, which can differ (accents, translations).
    pub imdb_id: Option<i64>,
}

/// ISO 639-2 (what mpv and our settings use) → OpenSubtitles language codes.
pub fn os_langs(iso: &str) -> &'static [&'static str] {
    match iso.to_ascii_lowercase().as_str() {
        "eng" | "en" => &["en"],
        "por" | "pt" | "pob" => &["pt-br", "pt-pt"],
        "spa" | "es" => &["es"],
        "fre" | "fra" | "fr" => &["fr"],
        "ger" | "deu" | "de" => &["de"],
        "ita" | "it" => &["it"],
        "jpn" | "ja" => &["ja"],
        "rus" | "ru" => &["ru"],
        "ara" | "ar" => &["ar"],
        "chi" | "zho" | "zh" => &["zh-cn", "zh-tw"],
        "kor" | "ko" => &["ko"],
        "pol" | "pl" => &["pl"],
        "tur" | "tr" => &["tr"],
        "dut" | "nld" | "nl" => &["nl"],
        "swe" | "sv" => &["sv"],
        "ind" | "id" => &["id"],
        "vie" | "vi" => &["vi"],
        "tha" | "th" => &["th"],
        _ => &[],
    }
}

/// OpenSubtitles code → ISO 639-2 for the saved file name (so mpv's --slang matches).
pub fn iso_lang(os: &str) -> String {
    let os = os.to_ascii_lowercase();
    let base = os.split('-').next().unwrap_or(&os);
    match base {
        "en" => "eng",
        "pt" => "por",
        "es" => "spa",
        "fr" => "fre",
        "de" => "ger",
        "it" => "ita",
        "ja" => "jpn",
        "ru" => "rus",
        "ar" => "ara",
        "zh" => "chi",
        "ko" => "kor",
        "pl" => "pol",
        "tr" => "tur",
        "nl" => "dut",
        "sv" => "swe",
        "id" => "ind",
        "vi" => "vie",
        "th" => "tha",
        other => return other.to_string(),
    }
    .to_string()
}

/// OpenSubtitles "moviehash": file size + wrapping sum of the first and last
/// 64 KiB read as little-endian u64s, as 16 hex digits.
pub fn moviehash(path: &Path) -> Result<String> {
    const CHUNK: u64 = 64 * 1024;
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    if size < CHUNK * 2 {
        bail!("file too small for a moviehash");
    }
    let mut hash = size;
    let mut buf = vec![0u8; CHUNK as usize];
    for offset in [0, size - CHUNK] {
        f.seek(SeekFrom::Start(offset))?;
        f.read_exact(&mut buf)?;
        for w in buf.chunks_exact(8) {
            hash = hash.wrapping_add(u64::from_le_bytes(w.try_into().unwrap()));
        }
    }
    Ok(format!("{hash:016x}"))
}

/// Query string with parameters sorted, lowercase values (the API redirects otherwise).
pub fn search_url(q: &SubQuery) -> String {
    let mut langs: Vec<&str> = q.langs.iter().flat_map(|l| os_langs(l).iter().copied()).collect();
    langs.sort_unstable();
    langs.dedup();
    let mut params: Vec<(&str, String)> = Vec::new();
    if let Some(e) = q.episode {
        params.push(("episode_number", e.to_string()));
    }
    if let Some(id) = q.imdb_id.filter(|_| q.episode.is_none()) {
        params.push(("imdb_id", id.to_string()));
    }
    if !langs.is_empty() {
        params.push(("languages", langs.join(",")));
    }
    if let Some(h) = &q.moviehash {
        params.push(("moviehash", h.to_lowercase()));
    }
    if let Some(id) = q.imdb_id.filter(|_| q.episode.is_some()) {
        params.push(("parent_imdb_id", id.to_string()));
    }
    if q.imdb_id.is_none() {
        params.push(("query", q.title.to_lowercase()));
    }
    if let Some(s) = q.season.filter(|_| q.episode.is_some()) {
        params.push(("season_number", s.to_string()));
    }
    // "all" is the default; leaving defaults out gets more cache hits on their side.
    if q.episode.is_some() {
        params.push(("type", "episode".to_string()));
    }
    let qs: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", urlencoding::encode(v))).collect();
    format!("{API}/subtitles?{}", qs.join("&"))
}

pub async fn search(http: &Http, api_key: &str, q: &SubQuery) -> Result<Vec<SubtitleHit>> {
    let url = search_url(q);
    let text = http
        .fetch_cached("opensubtitles", INTERVAL, &url, SEARCH_TTL, |c| {
            c.get(&url).header("Api-Key", api_key).header("User-Agent", UA).header("Accept", "application/json")
        })
        .await?;
    parse_search(&text)
}

pub fn parse_search(text: &str) -> Result<Vec<SubtitleHit>> {
    let r: SearchResponse = serde_json::from_str(text).context("unexpected OpenSubtitles response")?;
    let mut hits: Vec<SubtitleHit> = r
        .data
        .into_iter()
        .filter_map(|d| {
            let a = d.attributes;
            let file = a.files.into_iter().next()?;
            Some(SubtitleHit {
                file_id: file.file_id,
                language: a.language.unwrap_or_default(),
                release: a.release.unwrap_or_default(),
                file_name: file.file_name,
                downloads: a.download_count.unwrap_or(0),
                hearing_impaired: a.hearing_impaired.unwrap_or(false),
                machine_translated: a.machine_translated.unwrap_or(false) || a.ai_translated.unwrap_or(false),
                trusted: a.from_trusted.unwrap_or(false),
                hash_match: a.moviehash_match.unwrap_or(false),
            })
        })
        .collect();
    // Exact-file matches first, then human translations, then popularity.
    hits.sort_by(|a, b| {
        b.hash_match
            .cmp(&a.hash_match)
            .then(a.machine_translated.cmp(&b.machine_translated))
            .then(b.downloads.cmp(&a.downloads))
    });
    Ok(hits)
}

/// The subtitle to download without asking: never machine-translated, in
/// a preferred language, and made for this exact file (hash match). When the
/// title was identified by IMDb id (`precise`), a well-rated subtitle for it
/// is accepted too. Exact matches first, then language order, non-SDH,
/// trusted uploaders, popularity.
pub fn pick_auto<'a>(hits: &'a [SubtitleHit], prefs: &[String], precise: bool) -> Option<&'a SubtitleHit> {
    let rank = |h: &SubtitleHit| {
        let lang = crate::probe::norm_lang(&h.language);
        prefs.iter().position(|p| crate::probe::norm_lang(p) == lang)
    };
    hits.iter()
        .filter(|h| !h.machine_translated && (h.hash_match || precise))
        .filter_map(|h| rank(h).map(|r| (h, r)))
        .min_by_key(|(h, r)| (!h.hash_match, *r, h.hearing_impaired, !h.trusted, std::cmp::Reverse(h.downloads)))
        .map(|(h, _)| h)
}

/// The daily download allowance is used up.
#[derive(Debug, thiserror::Error)]
#[error("OpenSubtitles daily download limit reached{}", .reset.map(|r| format!(" (resets {} UTC)", r.format("%H:%M"))).unwrap_or_default())]
pub struct QuotaExceeded {
    pub reset: Option<chrono::DateTime<chrono::Utc>>,
}

pub struct Downloaded {
    pub bytes: Vec<u8>,
    /// Downloads left today, and when the count resets.
    pub remaining: Option<i64>,
    pub reset: Option<chrono::DateTime<chrono::Utc>>,
}

/// Download one subtitle file's bytes. Uses the account's daily quota.
pub async fn download(http: &Http, api_key: &str, file_id: i64) -> Result<Downloaded> {
    let body = json!({ "file_id": file_id });
    let resp = http
        .send("opensubtitles", INTERVAL, |c| {
            c.post(format!("{API}/download"))
                .header("Api-Key", api_key)
                .header("User-Agent", UA)
                .header("Accept", "application/json")
                .json(&body)
        })
        .await;
    // 406 is how the API refuses a download over the daily quota.
    let resp = match resp {
        Err(e) if e.downcast_ref::<crate::http::StatusError>().is_some_and(|s| s.status.as_u16() == 406) => {
            return Err(QuotaExceeded { reset: None }.into());
        }
        r => r?,
    };
    let d: DownloadResponse = resp.json().await.context("unexpected OpenSubtitles download response")?;
    let reset = d.reset_time_utc.as_deref().and_then(|t| t.parse().ok());
    let Some(link) = d.link else {
        if d.remaining.is_some_and(|r| r <= 0) {
            return Err(QuotaExceeded { reset }.into());
        }
        anyhow::bail!(d.message.unwrap_or_else(|| "no download link".into()));
    };
    let bytes = http.send("opensubtitles-files", INTERVAL, |c| c.get(&link)).await?.bytes().await?;
    Ok(Downloaded { bytes: bytes.to_vec(), remaining: d.remaining, reset })
}

/// `/x/Show - 01.mkv` + "pt-BR" → `/x/Show - 01.por.srt` (adds .2, .3 if taken).
pub fn sub_path(video: &Path, os_lang: &str, ext: &str) -> PathBuf {
    let stem = video.file_stem().unwrap_or_default().to_string_lossy();
    let dir = video.parent().unwrap_or(Path::new("."));
    let lang = iso_lang(os_lang);
    let first = dir.join(format!("{stem}.{lang}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{stem}.{lang}{n}.{ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    data: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    attributes: Attributes,
}

#[derive(Deserialize)]
struct Attributes {
    language: Option<String>,
    release: Option<String>,
    download_count: Option<u64>,
    hearing_impaired: Option<bool>,
    machine_translated: Option<bool>,
    ai_translated: Option<bool>,
    from_trusted: Option<bool>,
    moviehash_match: Option<bool>,
    #[serde(default)]
    files: Vec<SubFile>,
}

#[derive(Deserialize)]
struct SubFile {
    file_id: i64,
    file_name: Option<String>,
}

#[derive(Deserialize)]
struct DownloadResponse {
    link: Option<String>,
    message: Option<String>,
    remaining: Option<i64>,
    reset_time_utc: Option<String>,
}
