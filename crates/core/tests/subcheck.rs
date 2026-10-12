use std::path::Path;

use sea_core::{paths::AppPaths, subcheck, Core, Settings};

fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = id.to_be_bytes().iter().copied().skip_while(|b| *b == 0).collect();
    out.push(0x01);
    out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out
}

/// A Matroska header with one video and one Italian audio track, no subtitles.
fn italian_film(path: &Path) {
    let video = el(0xAE, &el(0x83, &[1]));
    let audio = el(0xAE, &[el(0x83, &[2]), el(0x22B59C, b"ita")].concat());
    let seg = el(0x1654AE6B, &[video, audio].concat());
    let mut file = el(0x1A45DFA3, &el(0x4282, b"matroska"));
    file.extend(el(0x18538067, &seg));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, file).unwrap();
}

#[tokio::test]
async fn flags_files_without_usable_subtitles() {
    let dir = std::env::temp_dir().join(format!("sea_core_subcheck_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    core.save_settings(&Settings { library_dir: dir.join("media"), sub_langs: vec!["eng".into(), "por".into()], ..Default::default() })
        .await
        .unwrap();

    let film = dir.join("media/Movies/Film (2000)/Film.mkv");
    italian_film(&film);
    let media: i64 = sqlx::query_scalar("INSERT INTO media (kind, title) VALUES ('movie', 'Film') RETURNING id")
        .fetch_one(&core.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO episodes (media_id, season, number, file_path) VALUES (?, 1, 1, ?)")
        .bind(media)
        .bind(film.to_string_lossy().as_ref())
        .execute(&core.db)
        .await
        .unwrap();

    // Unchecked files are never flagged.
    assert_eq!(core.library().await.unwrap()[0].missing_subs, 0);
    assert_eq!(subcheck::check(&core.db, None).await.unwrap(), 1);
    assert_eq!(subcheck::check(&core.db, None).await.unwrap(), 0, "read once per file");
    let ep = &core.media(media).await.unwrap().episodes[0];
    assert_eq!((ep.subs.as_deref(), ep.audio.as_deref()), (Some(""), Some("ita")));
    assert!(ep.missing_subs);
    assert_eq!(core.library().await.unwrap()[0].missing_subs, 1);

    // No key: fetching says so instead of silently doing nothing.
    let err = core.fetch_missing_subtitles(media).await.unwrap_err();
    assert!(err.to_string().contains("OpenSubtitles"), "{err}");

    // A Portuguese subtitle file next to it fixes it, after a recheck.
    std::fs::write(film.with_file_name("Film.pt-BR.srt"), "1\n00:00:00,000 --> 00:00:01,000\nolá\n").unwrap();
    subcheck::recheck_all(&core.db).await.unwrap();
    subcheck::check(&core.db, None).await.unwrap();
    assert!(!core.media(media).await.unwrap().episodes[0].missing_subs);

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn service_pushback_pauses_instead_of_retrying() {
    use std::time::Duration;
    use sea_core::http::StatusError;
    use sea_core::subs::QuotaExceeded;

    let status = |code: u16| -> anyhow::Error {
        StatusError { bucket: "opensubtitles", status: reqwest::StatusCode::from_u16(code).unwrap(), detail: String::new() }.into()
    };
    let hour = Duration::from_secs(3600);
    assert_eq!(subcheck::pushback(&status(429)), Some(hour));
    assert_eq!(subcheck::pushback(&status(401)), Some(24 * hour));
    assert_eq!(subcheck::pushback(&status(503)), Some(hour / 2));
    // A missing file or bad response is about that one file: no pause.
    assert_eq!(subcheck::pushback(&status(404)), None);
    assert_eq!(subcheck::pushback(&anyhow::anyhow!("the video file is missing on disk")), None);
    // Quota: until the reset time the API gave (plus a minute), or a day.
    let reset = chrono::Utc::now() + chrono::Duration::hours(2);
    let wait = subcheck::pushback(&QuotaExceeded { reset: Some(reset) }.into()).unwrap();
    assert!(wait > Duration::from_secs(7100) && wait < Duration::from_secs(7300), "{wait:?}");
    assert_eq!(subcheck::pushback(&QuotaExceeded { reset: None }.into()), Some(24 * hour));
    // Wrapped in context, still recognized.
    assert_eq!(subcheck::pushback(&status(429).context("searching")), Some(hour));
}
