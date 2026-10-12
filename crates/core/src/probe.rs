//! What subtitles and audio a video carries, without playing it: track
//! headers of Matroska (MKV/WebM) and MP4 files, plus subtitle files next to
//! the video. Read-only; only headers are read.
//!
//! Languages come out as ISO 639-2 ("eng", "por"); "und" when untagged.
//! Subtitle entries for Signs & Songs/forced tracks get a ":signs" suffix,
//! since they don't count as having subtitles.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{bail, Result};

use crate::player::SubTrack;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
    Sub,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub kind: TrackKind,
    /// As stored in the file ("eng", "en-US", "und"...).
    pub lang: Option<String>,
    pub name: Option<String>,
    pub forced: bool,
}

/// Subtitle and audio languages of one video file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileLangs {
    pub subs: Vec<String>,
    pub audio: Vec<String>,
}

impl FileLangs {
    pub fn subs_csv(&self) -> String {
        self.subs.join(",")
    }
    pub fn audio_csv(&self) -> String {
        self.audio.join(",")
    }
}

/// Embedded tracks plus subtitle files next to the video. Formats we can't
/// read (AVI, TS...) count as having no embedded tracks.
pub fn file_langs(video: &Path) -> Result<FileLangs> {
    let mut f = std::io::BufReader::new(std::fs::File::open(video)?);
    let tracks = match sniff(&mut f)? {
        Format::Matroska => matroska_tracks(&mut f)?,
        Format::Mp4 => mp4_tracks(&mut f)?,
        Format::Other => Vec::new(),
    };
    let mut out = FileLangs::default();
    for t in &tracks {
        let lang = t.lang.as_deref().map(norm_lang).unwrap_or_else(|| "und".into());
        match t.kind {
            TrackKind::Audio => push_unique(&mut out.audio, lang),
            TrackKind::Sub => {
                let as_mpv = SubTrack {
                    kind: "sub".into(),
                    title: t.name.clone(),
                    forced: t.forced,
                    ..Default::default()
                };
                push_unique(&mut out.subs, if as_mpv.is_signs() { format!("{lang}:signs") } else { lang });
            }
            _ => {}
        }
    }
    for f in crate::library::sidecars(video) {
        let is_sub = f.extension().is_some_and(|e| ["ass", "ssa", "srt", "vtt", "sub", "idx"].iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !is_sub {
            continue;
        }
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let stem_len = video.file_stem().map_or(0, |s| s.to_string_lossy().len());
        let (lang, signs) = sidecar_lang(&name[stem_len.min(name.len())..]);
        push_unique(&mut out.subs, if signs { format!("{lang}:signs") } else { lang });
    }
    Ok(out)
}

fn push_unique(v: &mut Vec<String>, s: String) {
    if !v.contains(&s) {
        v.push(s);
    }
}

/// "en", "eng", "pt-BR", "pob" → "eng"/"por"; empty → "und".
pub fn norm_lang(l: &str) -> String {
    let l = l.trim();
    if l.is_empty() {
        return "und".into();
    }
    crate::player::lang_key(l)
}

/// Language and signs-ness from what follows the video's name in a subtitle
/// file: ".eng.srt", ".en.forced.ass", ".pt-BR.srt", ".signs.ass", ".eng2.srt"
/// (a second file), or just ".ass" (untagged).
pub fn sidecar_lang(rest: &str) -> (String, bool) {
    let tokens: Vec<&str> = rest.split('.').filter(|t| !t.is_empty()).collect();
    let tokens = &tokens[..tokens.len().saturating_sub(1)]; // drop the extension
    let mut lang = None;
    let mut signs = false;
    for t in tokens {
        let low = t.to_ascii_lowercase();
        if ["signs", "songs", "forced", "sign", "s&s"].contains(&low.as_str()) {
            signs = true;
            continue;
        }
        let base = low.trim_end_matches(|c: char| c.is_ascii_digit());
        let code = base.split(['-', '_']).next().unwrap_or("");
        if lang.is_none() && (code.len() == 2 || code.len() == 3) && code.chars().all(|c| c.is_ascii_alphabetic()) {
            lang = Some(norm_lang(base));
        }
    }
    (lang.unwrap_or_else(|| "und".into()), signs)
}

/// Whether to warn that a file has no subtitles the viewer can use: none
/// in the preferred languages (untagged ones count, they're usually the
/// release's own), and the audio isn't already in the first one.
pub fn subs_missing(subs: &str, audio: &str, prefs: &[String]) -> bool {
    let Some(first) = prefs.first() else { return false };
    let prefs: Vec<String> = prefs.iter().map(|p| norm_lang(p)).collect();
    let dialogue = subs.split(',').filter(|s| !s.is_empty() && !s.ends_with(":signs"));
    for s in dialogue {
        if s == "und" || prefs.iter().any(|p| p == s) {
            return false;
        }
    }
    let first = norm_lang(first);
    !audio.split(',').any(|a| a == first)
}

enum Format {
    Matroska,
    Mp4,
    Other,
}

fn sniff(f: &mut (impl Read + Seek)) -> Result<Format> {
    let mut head = [0u8; 12];
    let n = read_up_to(f, &mut head)?;
    f.seek(SeekFrom::Start(0))?;
    Ok(if n >= 4 && head[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        Format::Matroska
    } else if n >= 8 && &head[4..8] == b"ftyp" {
        Format::Mp4
    } else {
        Format::Other
    })
}

fn read_up_to(f: &mut impl Read, buf: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

// ------------------------------------------------------------- Matroska

const EBML: u64 = 0x1A45DFA3;
const SEGMENT: u64 = 0x18538067;
const TRACKS: u64 = 0x1654AE6B;
const CLUSTER: u64 = 0x1F43B675;
const TRACK_ENTRY: u64 = 0xAE;
const TRACK_TYPE: u64 = 0x83;
const LANGUAGE: u64 = 0x22B59C;
const LANGUAGE_BCP47: u64 = 0x22B59D;
const NAME: u64 = 0x536E;
const FLAG_FORCED: u64 = 0x55AA;
/// Tracks headers are small; anything bigger is a broken file.
const MAX_TRACKS_SIZE: u64 = 4 << 20;

/// Variable-length integer. IDs keep their length marker, sizes don't;
/// an all-ones size means "unknown".
fn vint(f: &mut impl Read, keep_marker: bool) -> Result<Option<u64>> {
    let mut first = [0u8; 1];
    if f.read(&mut first)? == 0 {
        return Ok(None);
    }
    let len = first[0].leading_zeros() as usize + 1;
    if len > 8 {
        bail!("bad EBML number");
    }
    let mut v = if keep_marker { u64::from(first[0]) } else { u64::from(first[0]) & (0xFF >> len) };
    let mut all_ones = v == (0xFF >> len);
    let mut rest = [0u8; 7];
    f.read_exact(&mut rest[..len - 1])?;
    for b in &rest[..len - 1] {
        v = (v << 8) | u64::from(*b);
        all_ones &= *b == 0xFF;
    }
    Ok(Some(if !keep_marker && all_ones { u64::MAX } else { v }))
}

fn element(f: &mut impl Read) -> Result<Option<(u64, u64)>> {
    let Some(id) = vint(f, true)? else { return Ok(None) };
    let size = vint(f, false)?.ok_or_else(|| anyhow::anyhow!("truncated EBML element"))?;
    Ok(Some((id, size)))
}

pub fn matroska_tracks(f: &mut (impl Read + Seek)) -> Result<Vec<Track>> {
    let (id, size) = element(f)?.ok_or_else(|| anyhow::anyhow!("empty file"))?;
    if id != EBML {
        bail!("not a Matroska file");
    }
    f.seek(SeekFrom::Current(size as i64))?;
    let (id, seg_size) = element(f)?.ok_or_else(|| anyhow::anyhow!("no segment"))?;
    if id != SEGMENT {
        bail!("no Matroska segment");
    }
    let seg_end = if seg_size == u64::MAX { u64::MAX } else { f.stream_position()? + seg_size };
    while f.stream_position()? < seg_end {
        let Some((id, size)) = element(f)? else { break };
        if id == TRACKS {
            if size > MAX_TRACKS_SIZE {
                bail!("Matroska track list too large");
            }
            let mut body = vec![0u8; size as usize];
            f.read_exact(&mut body)?;
            return parse_track_entries(&body);
        }
        // Track info comes before the media data in every muxer we know of.
        if id == CLUSTER || size == u64::MAX {
            break;
        }
        f.seek(SeekFrom::Current(size as i64))?;
    }
    Ok(Vec::new())
}

fn children(body: &[u8]) -> Result<Vec<(u64, &[u8])>> {
    let mut out = Vec::new();
    let mut cur = std::io::Cursor::new(body);
    while (cur.position() as usize) < body.len() {
        let Some((id, size)) = element(&mut cur)? else { break };
        let start = cur.position() as usize;
        let end = start.checked_add(size as usize).filter(|e| *e <= body.len()).ok_or_else(|| anyhow::anyhow!("truncated Matroska element"))?;
        out.push((id, &body[start..end]));
        cur.set_position(end as u64);
    }
    Ok(out)
}

fn uint(b: &[u8]) -> u64 {
    b.iter().fold(0, |v, x| (v << 8) | u64::from(*x))
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').to_string()
}

fn parse_track_entries(body: &[u8]) -> Result<Vec<Track>> {
    let mut out = Vec::new();
    for (id, entry) in children(body)? {
        if id != TRACK_ENTRY {
            continue;
        }
        // Matroska's default language is English when the element is absent.
        let (mut kind, mut lang, mut bcp47, mut name, mut forced) = (TrackKind::Other, Some("eng".to_string()), None, None, false);
        for (id, v) in children(entry)? {
            match id {
                TRACK_TYPE => {
                    kind = match uint(v) {
                        1 => TrackKind::Video,
                        2 => TrackKind::Audio,
                        17 => TrackKind::Sub,
                        _ => TrackKind::Other,
                    }
                }
                LANGUAGE => lang = Some(text(v)),
                LANGUAGE_BCP47 => bcp47 = Some(text(v)),
                NAME => name = Some(text(v)),
                FLAG_FORCED => forced = uint(v) == 1,
                _ => {}
            }
        }
        out.push(Track { kind, lang: bcp47.or(lang), name, forced });
    }
    Ok(out)
}

// ------------------------------------------------------------------ MP4

/// moov holds every track header; tens of MB means something is wrong.
const MAX_MOOV_SIZE: u64 = 64 << 20;

/// Box header: (type, body size, header size). Size 0 = to the end.
fn mp4_box(f: &mut impl Read, remaining: u64) -> Result<Option<([u8; 4], u64)>> {
    let mut h = [0u8; 8];
    if read_up_to(f, &mut h)? < 8 {
        return Ok(None);
    }
    let size = u64::from(u32::from_be_bytes(h[..4].try_into().unwrap()));
    let kind: [u8; 4] = h[4..8].try_into().unwrap();
    let body = match size {
        0 => remaining.saturating_sub(8),
        1 => {
            let mut big = [0u8; 8];
            f.read_exact(&mut big)?;
            u64::from_be_bytes(big).checked_sub(16).ok_or_else(|| anyhow::anyhow!("bad MP4 box"))?
        }
        s => s.checked_sub(8).ok_or_else(|| anyhow::anyhow!("bad MP4 box"))?,
    };
    Ok(Some((kind, body)))
}

pub fn mp4_tracks(f: &mut (impl Read + Seek)) -> Result<Vec<Track>> {
    let len = f.seek(SeekFrom::End(0))?;
    f.seek(SeekFrom::Start(0))?;
    while f.stream_position()? < len {
        let pos = f.stream_position()?;
        let Some((kind, size)) = mp4_box(f, len - pos)? else { break };
        if &kind == b"moov" {
            if size > MAX_MOOV_SIZE {
                bail!("MP4 header too large");
            }
            let mut body = vec![0u8; size as usize];
            f.read_exact(&mut body)?;
            return parse_moov(&body);
        }
        f.seek(SeekFrom::Current(size as i64))?;
    }
    Ok(Vec::new())
}

fn boxes(body: &[u8]) -> Result<Vec<([u8; 4], &[u8])>> {
    let mut out = Vec::new();
    let mut cur = std::io::Cursor::new(body);
    while (cur.position() as usize) < body.len() {
        let remaining = body.len() as u64 - cur.position();
        let Some((kind, size)) = mp4_box(&mut cur, remaining)? else { break };
        let start = cur.position() as usize;
        let end = start.checked_add(size as usize).filter(|e| *e <= body.len()).ok_or_else(|| anyhow::anyhow!("truncated MP4 box"))?;
        out.push((kind, &body[start..end]));
        cur.set_position(end as u64);
    }
    Ok(out)
}

fn parse_moov(moov: &[u8]) -> Result<Vec<Track>> {
    let mut out = Vec::new();
    for (kind, trak) in boxes(moov)? {
        if &kind != b"trak" {
            continue;
        }
        let Some((_, mdia)) = boxes(trak)?.into_iter().find(|(k, _)| k == b"mdia") else { continue };
        let (mut track_kind, mut lang) = (TrackKind::Other, None);
        for (k, b) in boxes(mdia)? {
            match &k {
                // version/flags(4) pre_defined(4) handler_type(4)
                b"hdlr" if b.len() >= 12 => {
                    track_kind = match &b[8..12] {
                        b"vide" => TrackKind::Video,
                        b"soun" => TrackKind::Audio,
                        b"sbtl" | b"text" | b"subp" => TrackKind::Sub,
                        _ => TrackKind::Other,
                    }
                }
                b"mdhd" if !b.is_empty() => {
                    // Times are 4 bytes each in version 0, 8 in version 1.
                    let at = if b[0] == 1 { 4 + 8 + 8 + 4 + 8 } else { 4 + 4 + 4 + 4 + 4 };
                    if let Some(code) = b.get(at..at + 2) {
                        lang = Some(mp4_lang(u16::from_be_bytes([code[0], code[1]])));
                    }
                }
                _ => {}
            }
        }
        out.push(Track { kind: track_kind, lang, name: None, forced: false });
    }
    Ok(out)
}

/// ISO 639-2 packed as three 5-bit letters (each minus 0x60).
fn mp4_lang(code: u16) -> String {
    (0..3).rev().map(|i| char::from((((code >> (i * 5)) & 0x1F) as u8) + 0x60)).collect()
}
