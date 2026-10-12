//! Player tests drive the real mpv with a generated test video. They're
//! skipped (pass trivially) on machines without mpv.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sea_core::paths::AppPaths;
use sea_core::player::{find_mpv, mpv_args, pick_subs, PlayRequest, Player, PlayerEvent, SubChoice, SubTrack};
use sea_core::Core;
use tokio_util::sync::CancellationToken;

const HEADLESS: [&str; 3] = ["--no-config", "--vo=null", "--ao=null"];

fn mpv() -> Option<PathBuf> {
    let m = find_mpv(None);
    if m.is_none() {
        eprintln!("mpv not installed; skipping");
    }
    m
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sea_player_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn headless() -> Vec<String> {
    HEADLESS.iter().map(|s| s.to_string()).collect()
}

async fn last_event(rx: &mut tokio::sync::mpsc::Receiver<PlayerEvent>, within: Duration) -> PlayerEvent {
    let mut last = None;
    let _ = tokio::time::timeout(within, async {
        while let Some(ev) = rx.recv().await {
            last = Some(ev);
        }
    })
    .await;
    last.expect("no player events")
}

#[test]
fn builds_mpv_arguments() {
    let dir = tmp("args");
    std::fs::create_dir_all(dir.join("Fonts")).unwrap();
    let req = PlayRequest {
        target: dir.join("ep.mkv").to_string_lossy().into_owned(),
        title: "Show - 03".into(),
        start_s: 61.5,
        audio_langs: vec!["jpn".into(), "eng".into()],
        sub_langs: vec!["por".into(), "eng".into()],
        extra_args: vec![],
        ..Default::default()
    };
    let a = mpv_args(&req, "PIPE");
    assert!(a.contains(&"--alang=jpn,eng".to_string()));
    assert!(a.contains(&"--slang=por,eng".to_string()));
    assert!(a.contains(&"--start=61.5".to_string()));
    assert!(a.contains(&"--input-ipc-server=PIPE".to_string()));
    assert!(a.contains(&"--audio-file-auto=fuzzy".to_string()));
    assert!(a.iter().any(|x| x.starts_with("--sub-fonts-dir=") && x.ends_with("Fonts")));
    // The file comes last, after "--", so odd names can't be read as options.
    assert_eq!(a[a.len() - 2], "--");
    assert_eq!(a.last().unwrap(), &req.target);

    // Short resume positions are ignored, empty language lists add nothing.
    let a = mpv_args(&PlayRequest { target: "x.mkv".into(), start_s: 3.0, ..Default::default() }, "P");
    assert!(!a.iter().any(|x| x.starts_with("--start") || x.starts_with("--alang") || x.starts_with("--slang")));
}

#[tokio::test]
async fn plays_to_the_end_and_reports_watched() {
    let Some(mpv) = mpv() else { return };
    let player = Player::new(tmp("eof"), CancellationToken::new());
    let req = PlayRequest {
        target: "av://lavfi:testsrc=duration=2:rate=10:size=160x120".into(),
        title: "test".into(),
        extra_args: headless(),
        ..Default::default()
    };
    let mut rx = player.play(&mpv, req, Some(1), Some(1)).await.unwrap();
    match last_event(&mut rx, Duration::from_secs(20)).await {
        PlayerEvent::Ended { watched, duration_s, .. } => {
            assert!(watched);
            assert!(duration_s.is_some_and(|d| (d - 2.0).abs() < 0.5), "{duration_s:?}");
        }
        e => panic!("expected Ended, got {e:?}"),
    }
    assert!(player.now_playing().await.is_none());
}

#[tokio::test]
async fn stop_closes_mpv_without_marking_watched() {
    let Some(mpv) = mpv() else { return };
    let player = Player::new(tmp("stop"), CancellationToken::new());
    let req = PlayRequest {
        target: "av://lavfi:testsrc=duration=600:rate=10:size=160x120".into(),
        title: "long".into(),
        extra_args: headless(),
        ..Default::default()
    };
    let mut rx = player.play(&mpv, req, None, None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let np = player.now_playing().await.expect("should be playing");
    assert_eq!(np.title, "long");

    let t = std::time::Instant::now();
    player.stop().await;
    match last_event(&mut rx, Duration::from_secs(10)).await {
        PlayerEvent::Ended { watched, position_s, .. } => {
            assert!(!watched);
            assert!(position_s < 60.0);
        }
        e => panic!("expected Ended, got {e:?}"),
    }
    assert!(t.elapsed() < Duration::from_secs(5), "mpv took {:?} to close", t.elapsed());
}

fn encode_clip(mpv: &Path, out: &Path, secs: u32) {
    let status = std::process::Command::new(mpv)
        .args(["--no-config", "--msg-level=all=error"])
        .arg(format!("av://lavfi:testsrc=duration={secs}:rate=10:size=160x120"))
        .arg(format!("--o={}", out.display()))
        .status()
        .unwrap();
    assert!(status.success() && out.exists(), "mpv could not encode a test clip");
}

#[tokio::test]
async fn core_play_marks_episode_watched() {
    let Some(mpv) = mpv() else { return };
    let root = tmp("core");
    let clip = root.join("Show - 01.mkv");
    encode_clip(&mpv, &clip, 2);

    let core = Core::start(AppPaths::at(root.join("data"))).await.unwrap();
    let media_id = sqlx::query("INSERT INTO media (kind, title, audio_langs) VALUES ('anime', 'Show', 'eng')")
        .execute(&core.db)
        .await
        .unwrap()
        .last_insert_rowid();
    let ep = sqlx::query("INSERT INTO episodes (media_id, season, number, file_path) VALUES (?, 1, 1, ?)")
        .bind(media_id)
        .bind(clip.to_string_lossy().as_ref())
        .execute(&core.db)
        .await
        .unwrap()
        .last_insert_rowid();

    assert_eq!(core.next_episode(media_id).await.unwrap(), Some(ep));
    core.play_episode_with(ep, headless()).await.unwrap();

    let mut watched = false;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        watched = sqlx::query_scalar("SELECT watched FROM episodes WHERE id = ?").bind(ep).fetch_one(&core.db).await.unwrap();
        if watched {
            break;
        }
    }
    assert!(watched, "episode was not marked watched after playing to the end");
    assert_eq!(core.next_episode(media_id).await.unwrap(), None);

    core.set_watched(ep, false).await.unwrap();
    assert_eq!(core.next_episode(media_id).await.unwrap(), Some(ep));

    // Missing file → clear error instead of launching mpv.
    std::fs::remove_file(&clip).unwrap();
    let err = core.play_episode(ep).await.unwrap_err();
    assert!(err.to_string().contains("missing"), "{err}");

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}

fn sub(id: i64, lang: Option<&str>, title: Option<&str>) -> SubTrack {
    SubTrack { id, kind: "sub".into(), lang: lang.map(Into::into), title: title.map(Into::into), ..Default::default() }
}

fn langs(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| s.to_string()).collect()
}

#[test]
fn picks_dialogue_over_signs_and_layers_them() {
    // Dual-audio BD layout: Signs & Songs listed (and flagged default) first.
    let mut signs = sub(1, Some("eng"), Some("Signs & Songs"));
    signs.default = true;
    let tracks = vec![
        SubTrack { id: 1, kind: "audio".into(), lang: Some("jpn".into()), ..Default::default() },
        signs,
        sub(2, Some("eng"), Some("Full Subtitles")),
        sub(3, Some("por"), Some("Legendas")),
    ];
    let c = pick_subs(&tracks, &langs(&["eng", "por"]), true).unwrap();
    assert_eq!(c, SubChoice { main: Some(2), secondary: Some(1) });
    assert_eq!(pick_subs(&tracks, &langs(&["eng", "por"]), false).unwrap().secondary, None);
    // Titles tagged with their groups, dialogue track named "Dialogue".
    let mut signs = sub(1, Some("en"), Some("Signs & Songs@GroupA"));
    signs.default = true;
    let grouped = [signs, sub(2, Some("en"), Some("Dialogue@GroupB"))];
    assert_eq!(pick_subs(&grouped, &langs(&["eng"]), true).unwrap(), SubChoice { main: Some(2), secondary: Some(1) });
    // Language order decides between dialogue tracks.
    assert_eq!(pick_subs(&tracks, &langs(&["por", "eng"]), true).unwrap().main, Some(3));
}

#[test]
fn subtitle_track_edge_cases() {
    let pick = |t: &[SubTrack], l: &[&str]| pick_subs(t, &langs(l), true);

    // Only signs exist: still better than nothing.
    let t = [sub(1, Some("eng"), Some("Signs/Songs"))];
    assert_eq!(pick(&t, &["eng"]).unwrap(), SubChoice { main: Some(1), secondary: None });

    // A forced flag without a title counts as signs; SDH loses to plain.
    let mut forced = sub(1, Some("en"), None);
    forced.forced = true;
    let t = [forced, sub(2, Some("en"), Some("English SDH")), sub(3, Some("en-US"), Some("English"))];
    assert_eq!(pick(&t, &["eng"]).unwrap(), SubChoice { main: Some(3), secondary: Some(1) });

    // "Full (incl. Signs)" already carries the signs: no second copy.
    let t = [sub(1, Some("eng"), Some("Full Subtitles (incl. Signs)")), sub(2, Some("eng"), Some("Signs & Songs"))];
    assert_eq!(pick(&t, &["eng"]).unwrap(), SubChoice { main: Some(1), secondary: None });

    // pt-BR tags match "por"; tracks only in other languages leave mpv alone.
    let t = [sub(1, Some("pt-BR"), None), sub(2, Some("spa"), None)];
    assert_eq!(pick(&t, &["eng", "por"]).unwrap().main, Some(1));
    assert_eq!(pick(&[sub(1, Some("spa"), None)], &["eng"]), None);
    assert_eq!(pick(&t, &[]), None);

    // Untagged dialogue beats tagged signs; external file names are read too.
    let ext = SubTrack {
        external_filename: Some("/x/Show - 01.signs.eng.ass".into()),
        ..sub(1, Some("eng"), None)
    };
    let t = [ext, sub(2, None, None)];
    assert_eq!(pick(&t, &["eng"]).unwrap(), SubChoice { main: Some(2), secondary: Some(1) });
}

#[tokio::test]
async fn mpv_starts_on_dialogue_with_signs_on_top() {
    let Some(mpv) = mpv() else { return };
    let dir = tmp("subs");
    let clip = dir.join("Show - 01.mkv");
    encode_clip(&mpv, &clip, 30);
    let srt = "1\n00:00:00,000 --> 00:00:30,000\nhello\n";
    // The signs file sorts first, so plain --slang would start on it.
    std::fs::write(dir.join("Show - 01.eng.signs.srt"), srt).unwrap();
    std::fs::write(dir.join("Show - 01.eng.srt"), srt).unwrap();

    let player = Player::new(dir.join("ipc"), CancellationToken::new());
    let req = PlayRequest {
        target: clip.to_string_lossy().into_owned(),
        title: "subs".into(),
        sub_langs: langs(&["eng"]),
        signs_overlay: true,
        extra_args: headless(),
        ..Default::default()
    };
    let _rx = player.play(&mpv, req, None, None).await.unwrap();
    let mut picked = None;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        picked = player.now_playing().await.and_then(|n| n.subtitles);
        if picked.is_some() {
            break;
        }
    }
    player.stop().await;
    let picked = picked.expect("no subtitle choice reported");
    let (main, secondary) = picked.split_once(" + ").unwrap_or_else(|| panic!("no secondary: {picked}"));
    // mpv titles external tracks by what follows the video's name ("eng.srt").
    assert!(main.ends_with("eng.srt") && !main.contains("signs"), "{picked}");
    assert!(secondary.contains("signs"), "{picked}");
    let _ = std::fs::remove_dir_all(&dir);
}
