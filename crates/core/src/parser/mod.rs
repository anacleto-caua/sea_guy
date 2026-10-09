//! Release-name parser (anitomy-style heuristics).
//!
//! Turns names like `[Group] Show - 05v2 (1080p) [ABCD1234].mkv` or
//! `Show.S01E03.1080p.WEB-DL.x264-GRP` into structured data used for
//! matching, scoring and library import.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Release {
    pub title: String,
    pub group: Option<String>,
    pub season: Option<u32>,
    pub episodes: Option<Episodes>,
    pub version: Option<u32>,
    pub year: Option<u32>,
    /// Vertical resolution, e.g. 1080.
    pub resolution: Option<u32>,
    pub source: Option<Source>,
    pub video_codec: Option<VideoCodec>,
    pub bit_depth: Option<u8>,
    pub audio: Vec<AudioCodec>,
    pub dual_audio: bool,
    /// Multi-episode pack (range, whole season, or tagged batch/complete).
    pub batch: bool,
    pub checksum: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Episodes {
    Single(u32),
    Range(u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    BluRay,
    Web,
    Tv,
    Dvd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    Avc,
    Hevc,
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodec {
    Flac,
    Aac,
    Ac3,
    Eac3,
    Dd,
    Ddp,
    Dts,
    DtsHd,
    TrueHd,
    Opus,
    Mp3,
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(LEADING_TAG, r"^\s*([\[(])([^\])]*)[\])]\s*");
re!(SCENE_GROUP, r"-([A-Za-z0-9]*[A-Za-z][A-Za-z0-9]*)\s*$");
re!(SXXEYY, r"(?i)\bS(\d{1,2})[ ._-]?E(\d{1,4})(?:v(\d))?(?:-?E?(\d{1,4}))?\b");
re!(SEASON, r"(?i)\bS(\d{1,2})\b|\bSeason[ ._]?(\d{1,2})\b|\b(\d{1,2})(?:st|nd|rd|th)[ ._]Season\b");
re!(DASH_EP, r"\s-\s(\d{1,4})(?:v(\d))?(?:\s*[-~]\s*(\d{1,4})(?:v\d)?)?(?:\s|$|\[|\()");
re!(WORD_EP, r"(?i)\b(?:E|EP|Ep\.|Episode)\s?(\d{1,4})(?:v(\d))?\b");
re!(BRACKET_RANGE, r"[\[(](\d{1,4})\s?[-~]\s?(\d{1,4})[\])]");
re!(TRAILING_NUM, r"^(.*\S)\s+(\d{1,3})(?:v(\d))?$");
re!(YEAR_BRACKET, r"[\[(]((?:19|20)\d{2})[\])]");
re!(YEAR_BARE, r"\b((?:19|20)\d{2})\b");
re!(RESOLUTION, r"(?i)\b(\d{3,4})p\b|\b\d{3,4}x(\d{3,4})\b|\b(4K)\b");
re!(SOURCE, r"(?i)\b(BD(?:Rip|Remux)?|Blu-?Ray|WEB(?:-?DL|-?Rip)?|HDTV|TVRip|DVD(?:Rip)?)\b");
re!(VIDEO_CODEC, r"(?i)\b(x\.?26[45]|H[ .]?26[45]|HEVC|AVC|AV1)\b");
re!(BIT_DEPTH, r"(?i)\b(10|8)[ -]?bits?\b|\b(Hi10P?)\b");
re!(AUDIO, r"(?i)\b(FLAC|AAC(?:\d\.\d)?|E-?AC-?3|AC-?3|DDP?(?:\s?\d\.\d)?|DTS(?:-HD(?: MA)?)?|TrueHD|Opus|MP3)\b");
re!(DUAL_AUDIO, r"(?i)\b(dual[ -]?audio|multi[ -]?audio|dual)\b");
re!(BATCH, r"(?i)\b(batch|complete)\b");
// Pack suffixes on folder names: "Show + Bonus Episodes", "Show & Specials", "Show with OVAs".
re!(
    EXTRAS_SUFFIX,
    r"(?i)\s(?:\+|&|with|w/)\s*(?:the\s+)?(?:all\s+)?(?:bonus|extras?|specials?|ovas?|oads?|onas?|movies?|recaps?)(?:\s+(?:episodes?|eps?|features?|content))?\b"
);
re!(CHECKSUM, r"\[([0-9A-Fa-f]{8})\]");

const EXTENSIONS: &[&str] = &["mkv", "mp4", "avi", "m4v", "webm", "ts", "torrent"];

pub fn parse(name: &str) -> Release {
    let mut r = Release::default();

    let mut s = strip_extension(name.trim()).to_string();
    if !s.contains(' ') {
        s = despace(&s);
    }

    // Leading [Group], then any other leading (2018)/[tag] chunks.
    let mut rest: &str = &s;
    let mut first = true;
    while let Some(c) = LEADING_TAG.captures(rest) {
        let (open, inner) = (&c[1], c[2].trim());
        if let Some(y) = as_year(inner) {
            r.year = Some(y);
        } else if first && open == "[" && !is_metadata(inner) {
            r.group = Some(inner.to_string());
        }
        rest = &rest[c.get(0).unwrap().end()..];
        first = false;
    }
    // `full` keeps leading tags for value extraction; `rest` is where the title lives.
    let group_end = s.len() - rest.len();
    let mut full = s[..group_end].to_string() + rest;
    let mut rest = rest.to_string();

    // Scene style trailing "-GROUP".
    if r.group.is_none() {
        if let Some(c) = SCENE_GROUP.captures(&rest) {
            let (g, m) = (c[1].to_string(), c.get(0).unwrap());
            let (cut, len) = (m.start(), m.len());
            if !is_metadata(&g) {
                r.group = Some(g);
                rest.truncate(cut);
                full.truncate(full.len() - len);
            }
        }
    }

    // Episodes / season.
    if let Some(c) = SXXEYY.captures(&full) {
        r.season = c[1].parse().ok();
        let a: u32 = c[2].parse().unwrap_or(0);
        r.version = c.get(3).and_then(|m| m.as_str().parse().ok());
        r.episodes = Some(match c.get(4).and_then(|m| m.as_str().parse().ok()) {
            Some(b) if b > a => Episodes::Range(a, b),
            _ => Episodes::Single(a),
        });
    }
    if r.season.is_none() {
        if let Some(c) = SEASON.captures(&full) {
            r.season = (1..=3).find_map(|i| c.get(i)).and_then(|m| m.as_str().parse().ok());
        }
    }
    if r.episodes.is_none() {
        if let Some(c) = DASH_EP.captures(&full) {
            let a: u32 = c[1].parse().unwrap_or(0);
            r.version = c.get(2).and_then(|m| m.as_str().parse().ok());
            r.episodes = Some(match c.get(3).and_then(|m| m.as_str().parse().ok()) {
                Some(b) if b > a => Episodes::Range(a, b),
                _ => Episodes::Single(a),
            });
        } else if let Some(c) = WORD_EP.captures(&full) {
            r.episodes = c[1].parse().ok().map(Episodes::Single);
            r.version = c.get(2).and_then(|m| m.as_str().parse().ok());
        } else if let Some(c) = BRACKET_RANGE.captures(&full) {
            let (a, b): (u32, u32) = (c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0));
            if b > a {
                r.episodes = Some(Episodes::Range(a, b));
            }
        }
    }

    // Technical metadata.
    if r.year.is_none() {
        r.year = YEAR_BRACKET
            .captures(&full)
            .or_else(|| YEAR_BARE.captures_iter(&rest).filter(|c| c.get(0).unwrap().start() > 0).last())
            .and_then(|c| c[1].parse().ok());
    }
    r.resolution = RESOLUTION.captures(&full).and_then(|c| {
        if c.get(3).is_some() {
            Some(2160)
        } else {
            c.get(1).or(c.get(2)).and_then(|m| m.as_str().parse().ok())
        }
    });
    r.source = SOURCE.captures(&full).map(|c| source_of(&c[1]));
    r.video_codec = VIDEO_CODEC.captures(&full).map(|c| codec_of(&c[1]));
    r.bit_depth = BIT_DEPTH.captures(&full).map(|c| if c.get(2).is_some() { 10 } else { c[1].parse().unwrap_or(8) });
    for c in AUDIO.captures_iter(&full) {
        let a = audio_of(&c[1]);
        if !r.audio.contains(&a) {
            r.audio.push(a);
        }
    }
    r.dual_audio = DUAL_AUDIO.is_match(&full);
    r.checksum = CHECKSUM.captures(&full).map(|c| c[1].to_uppercase());

    // Title: everything in `rest` before the first metadata token or bracket.
    let mut end = rest.find(['[', '(']).unwrap_or(rest.len());
    for re in [&*SXXEYY, &*SEASON, &*WORD_EP, &*RESOLUTION, &*SOURCE, &*VIDEO_CODEC, &*BIT_DEPTH, &*AUDIO, &*DUAL_AUDIO, &*BATCH, &*EXTRAS_SUFFIX] {
        if let Some(m) = re.find(&rest) {
            end = end.min(m.start());
        }
    }
    if let Some(m) = DASH_EP.find(&rest) {
        end = end.min(m.start());
    }
    if let Some(y) = r.year {
        if let Some(m) = YEAR_BARE.find_iter(&rest).filter(|m| m.start() > 0 && m.as_str() == y.to_string()).last() {
            end = end.min(m.start());
        }
    }
    let mut title = clean_title(&rest[..end]);

    // "[Group] Show 03 [720p]": a bare trailing number is the episode.
    if r.episodes.is_none() && r.group.is_some() {
        if let Some(c) = TRAILING_NUM.captures(&title) {
            r.episodes = c[2].parse().ok().map(Episodes::Single);
            r.version = c.get(3).and_then(|m| m.as_str().parse().ok());
            title = clean_title(&c[1]);
        }
    }
    r.title = title;

    r.batch = BATCH.is_match(&full)
        || matches!(r.episodes, Some(Episodes::Range(..)))
        || (r.season.is_some() && r.episodes.is_none());
    r
}

fn strip_extension(s: &str) -> &str {
    match s.rsplit_once('.') {
        Some((stem, ext)) if EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext)) => stem,
        _ => s,
    }
}

/// Dots/underscores to spaces, but keep dots in "5.1" and "H.264".
fn despace(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    c.iter()
        .enumerate()
        .map(|(i, &ch)| {
            let prev = i.checked_sub(1).map(|j| c[j]);
            let next = c.get(i + 1);
            let keep = ch == '.'
                && matches!((prev, next), (Some(p), Some(n)) if n.is_ascii_digit() && (p.is_ascii_digit() || p.eq_ignore_ascii_case(&'h')));
            if (ch == '.' || ch == '_') && !keep { ' ' } else { ch }
        })
        .collect()
}

fn clean_title(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches([' ', '-', '~', '_', '.', ','])
        .trim()
        .to_string()
}

fn as_year(s: &str) -> Option<u32> {
    let y: u32 = s.parse().ok()?;
    (1900..2100).contains(&y).then_some(y)
}

fn is_metadata(s: &str) -> bool {
    [&*RESOLUTION, &*SOURCE, &*VIDEO_CODEC, &*AUDIO, &*BIT_DEPTH].iter().any(|re| re.is_match(s))
}

fn norm(s: &str) -> String {
    s.to_uppercase().replace(['-', ' ', '.'], "")
}

fn source_of(s: &str) -> Source {
    let u = norm(s);
    if u.starts_with("BD") || u.starts_with("BLU") {
        Source::BluRay
    } else if u.starts_with("WEB") {
        Source::Web
    } else if u.starts_with("DVD") {
        Source::Dvd
    } else {
        Source::Tv
    }
}

fn codec_of(s: &str) -> VideoCodec {
    let u = norm(s);
    if u.contains("265") || u == "HEVC" {
        VideoCodec::Hevc
    } else if u == "AV1" {
        VideoCodec::Av1
    } else {
        VideoCodec::Avc
    }
}

fn audio_of(s: &str) -> AudioCodec {
    let u = norm(s);
    match () {
        _ if u.starts_with("FLAC") => AudioCodec::Flac,
        _ if u.starts_with("AAC") => AudioCodec::Aac,
        _ if u.starts_with("EAC3") => AudioCodec::Eac3,
        _ if u.starts_with("AC3") => AudioCodec::Ac3,
        _ if u.starts_with("DDP") => AudioCodec::Ddp,
        _ if u.starts_with("DD") => AudioCodec::Dd,
        _ if u.starts_with("DTSHD") => AudioCodec::DtsHd,
        _ if u.starts_with("DTS") => AudioCodec::Dts,
        _ if u.starts_with("TRUEHD") => AudioCodec::TrueHd,
        _ if u.starts_with("OPUS") => AudioCodec::Opus,
        _ => AudioCodec::Mp3,
    }
}
