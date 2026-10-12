use std::io::Cursor;

use sea_core::probe::{matroska_tracks, mp4_tracks, sidecar_lang, subs_missing, Track, TrackKind};

// ---- tiny EBML writer (sizes always 8 bytes long, which Matroska allows)

fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = id.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect();
    out.push(0x01);
    out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out
}

fn track(kind: u8, lang: Option<&str>, name: Option<&str>, forced: bool) -> Vec<u8> {
    let mut body = el(0x83, &[kind]);
    if let Some(l) = lang {
        body.extend(el(0x22B59C, l.as_bytes()));
    }
    if let Some(n) = name {
        body.extend(el(0x536E, n.as_bytes()));
    }
    if forced {
        body.extend(el(0x55AA, &[1]));
    }
    el(0xAE, &body)
}

fn mkv(tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut seg = el(0x1549A966, b"info"); // Info, skipped
    seg.extend(el(0x1654AE6B, &tracks.concat()));
    seg.extend(el(0x1F43B675, &[0; 16])); // Cluster: stop here
    let mut out = el(0x1A45DFA3, &el(0x4282, b"matroska"));
    out.extend(el(0x18538067, &seg));
    out
}

#[test]
fn reads_matroska_tracks() {
    let file = mkv(&[
        track(1, None, None, false),
        track(2, Some("jpn"), None, false),
        track(17, Some("eng"), Some("Signs & Songs@GroupA"), false),
        track(17, None, Some("Dialogue@GroupB"), false),
    ]);
    let t = matroska_tracks(&mut Cursor::new(file)).unwrap();
    assert_eq!(t.len(), 4);
    assert_eq!(t[0].kind, TrackKind::Video);
    assert_eq!((t[1].kind, t[1].lang.as_deref()), (TrackKind::Audio, Some("jpn")));
    assert_eq!(t[2].name.as_deref(), Some("Signs & Songs@GroupA"));
    // No Language element means English in Matroska.
    assert_eq!((t[3].kind, t[3].lang.as_deref()), (TrackKind::Sub, Some("eng")));

    assert!(matroska_tracks(&mut Cursor::new(b"not a video".to_vec())).is_err());
}

// ---- tiny MP4 writer

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn mp4_trak(handler: &[u8; 4], lang: &str) -> Vec<u8> {
    let mut hdlr = vec![0; 8];
    hdlr.extend_from_slice(handler);
    hdlr.extend_from_slice(&[0; 12]);
    let l = lang.as_bytes();
    let packed = (u16::from(l[0] - 0x60) << 10) | (u16::from(l[1] - 0x60) << 5) | u16::from(l[2] - 0x60);
    let mut mdhd = vec![0; 20]; // version 0: flags, two dates, timescale, duration
    mdhd.extend_from_slice(&packed.to_be_bytes());
    mdhd.extend_from_slice(&[0; 2]);
    bx(b"trak", &bx(b"mdia", &[bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr)].concat()))
}

#[test]
fn reads_mp4_tracks_after_media_data() {
    let mut file = bx(b"ftyp", b"isom\0\0\0\0");
    file.extend(bx(b"mdat", &[0; 64]));
    file.extend(bx(b"moov", &[mp4_trak(b"vide", "und"), mp4_trak(b"soun", "ita"), mp4_trak(b"sbtl", "eng")].concat()));
    let t = mp4_tracks(&mut Cursor::new(file)).unwrap();
    let kinds: Vec<(TrackKind, Option<&str>)> = t.iter().map(|t: &Track| (t.kind, t.lang.as_deref())).collect();
    assert_eq!(
        kinds,
        [(TrackKind::Video, Some("und")), (TrackKind::Audio, Some("ita")), (TrackKind::Sub, Some("eng"))]
    );
}

#[test]
fn sidecar_names() {
    assert_eq!(sidecar_lang(".eng.srt"), ("eng".into(), false));
    assert_eq!(sidecar_lang(".en.forced.ass"), ("eng".into(), true));
    assert_eq!(sidecar_lang(".pt-BR.srt"), ("por".into(), false));
    assert_eq!(sidecar_lang(".por2.srt"), ("por".into(), false));
    assert_eq!(sidecar_lang(".signs.ass"), ("und".into(), true));
    assert_eq!(sidecar_lang(".ass"), ("und".into(), false));
}

#[test]
fn when_subtitles_count_as_missing() {
    let prefs = ["eng".to_string(), "por".to_string()];
    // An Italian film with no subtitles at all.
    assert!(subs_missing("", "ita", &prefs));
    // Only signs don't count; dialogue in any preferred language does.
    assert!(subs_missing("eng:signs", "jpn", &prefs));
    assert!(!subs_missing("eng:signs,eng", "jpn", &prefs));
    assert!(!subs_missing("por", "ita", &prefs));
    // Untagged subtitles are the release's own: trust them.
    assert!(!subs_missing("und", "jpn", &prefs));
    // Audio already in the first language: nothing to warn about.
    assert!(!subs_missing("", "eng", &prefs));
    // Other languages only, or no preferences at all.
    assert!(subs_missing("spa", "jpn", &prefs));
    assert!(!subs_missing("", "jpn", &[]));
}

/// SEA_PROBE_FILE=<video> cargo test -p sea_core --test probe -- --ignored --nocapture
#[test]
#[ignore]
fn live_probe() {
    let path = std::env::var("SEA_PROBE_FILE").expect("set SEA_PROBE_FILE");
    let langs = sea_core::probe::file_langs(std::path::Path::new(&path)).unwrap();
    println!("{langs:?}");
}
