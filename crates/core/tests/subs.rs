use std::path::PathBuf;

use sea_core::subs::{iso_lang, moviehash, os_langs, parse_search, pick_auto, search_url, sub_path, SubQuery, SubtitleHit};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sea_subs_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn parses_and_orders_results() {
    let hits = parse_search(include_str!("fixtures/opensubtitles_search.json")).unwrap();
    // Entry without files is dropped.
    assert_eq!(hits.len(), 3);
    // Exact file hash match first, machine translation last despite downloads.
    assert_eq!(hits.iter().map(|h| h.file_id).collect::<Vec<_>>(), vec![222, 111, 333]);
    assert!(hits[0].hash_match);
    assert_eq!(hits[0].language, "pt-BR");
    assert!(hits[1].trusted && !hits[1].machine_translated);
    assert!(hits[2].machine_translated);
}

#[test]
fn language_mapping() {
    assert_eq!(os_langs("eng"), &["en"]);
    assert_eq!(os_langs("por"), &["pt-br", "pt-pt"]);
    assert!(os_langs("xxx").is_empty());
    assert_eq!(iso_lang("pt-BR"), "por");
    assert_eq!(iso_lang("en"), "eng");
    assert_eq!(iso_lang("zh-TW"), "chi");
}

#[test]
fn builds_sorted_lowercase_query() {
    let q = SubQuery {
        title: "Some Show".into(),
        season: Some(1),
        episode: Some(3),
        moviehash: Some("00AB".into()),
        langs: vec!["por".into(), "eng".into()],
        imdb_id: None,
    };
    let url = search_url(&q);
    let qs = url.split_once('?').unwrap().1;
    assert_eq!(
        qs,
        "episode_number=3&languages=en%2Cpt-br%2Cpt-pt&moviehash=00ab&query=some%20show&season_number=1&type=episode"
    );

    // Movies: no season/episode, type=all.
    let q = SubQuery { title: "A Film".into(), langs: vec!["eng".into()], ..Default::default() };
    assert!(search_url(&q).ends_with("languages=en&query=a%20film&type=all"));
}

#[test]
fn imdb_ids_replace_the_title() {
    let q = SubQuery { title: "Malèna".into(), langs: vec!["eng".into()], imdb_id: Some(213847), ..Default::default() };
    assert!(search_url(&q).ends_with("imdb_id=213847&languages=en&type=all"));
    let q = SubQuery { title: "A Show".into(), season: Some(2), episode: Some(5), imdb_id: Some(42), ..Default::default() };
    assert!(search_url(&q).ends_with("episode_number=5&parent_imdb_id=42&season_number=2&type=episode"));
}

fn hit(file_id: i64, language: &str, downloads: u64) -> SubtitleHit {
    SubtitleHit {
        file_id,
        language: language.into(),
        release: String::new(),
        file_name: None,
        downloads,
        hearing_impaired: false,
        machine_translated: false,
        trusted: false,
        hash_match: false,
    }
}

#[test]
fn automatic_picks_are_strict() {
    let prefs = vec!["eng".to_string(), "por".to_string()];
    let popular = hit(1, "en", 9000);
    let exact_pt = SubtitleHit { hash_match: true, ..hit(2, "pt-BR", 10) };
    let machine = SubtitleHit { hash_match: true, machine_translated: true, ..hit(3, "en", 50) };
    let hits = [popular.clone(), exact_pt.clone(), machine];

    // Without an IMDb id only exact-file matches are taken, never machine ones.
    assert_eq!(pick_auto(&hits, &prefs, false).map(|h| h.file_id), Some(2));
    assert_eq!(pick_auto(std::slice::from_ref(&popular), &prefs, false), None);
    // An exact match beats language order and popularity even when precise.
    assert_eq!(pick_auto(&hits, &prefs, true).map(|h| h.file_id), Some(2));
    // Precise title, no exact match: preferred language, then non-SDH, then popularity.
    let sdh = SubtitleHit { hearing_impaired: true, ..hit(4, "en", 99999) };
    let pt = hit(5, "pt-PT", 99999);
    assert_eq!(pick_auto(&[pt, sdh, popular], &prefs, true).map(|h| h.file_id), Some(1));
    // Other languages never.
    assert_eq!(pick_auto(&[hit(6, "es", 5)], &prefs, true), None);
}

#[test]
fn moviehash_known_values() {
    let dir = tmp("hash");
    let f = dir.join("zeros.bin");
    // 128 KiB of zeros: the hash is just the size.
    std::fs::write(&f, vec![0u8; 131_072]).unwrap();
    assert_eq!(moviehash(&f).unwrap(), "0000000000020000");

    // One little-endian word of 1 in the first chunk adds exactly 1.
    let mut data = vec![0u8; 131_072];
    data[0] = 1;
    // And 2 in the last chunk's final word.
    data[131_064] = 2;
    std::fs::write(&f, data).unwrap();
    assert_eq!(moviehash(&f).unwrap(), "0000000000020003");

    std::fs::write(&f, vec![0u8; 1000]).unwrap();
    assert!(moviehash(&f).is_err(), "too small");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn subtitle_file_names_dont_overwrite() {
    let dir = tmp("names");
    let video = dir.join("Show - S01E03 [Grp].mkv");
    let first = sub_path(&video, "pt-BR", "srt");
    assert_eq!(first, dir.join("Show - S01E03 [Grp].por.srt"));
    std::fs::write(&first, "x").unwrap();
    assert_eq!(sub_path(&video, "pt-PT", "srt"), dir.join("Show - S01E03 [Grp].por2.srt"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Needs a key: `SEA_OPENSUBTITLES_KEY=... cargo test -p sea_core --test subs -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_search() {
    let Ok(key) = std::env::var("SEA_OPENSUBTITLES_KEY") else { return };
    let dir = tmp("live");
    let core = sea_core::Core::start(sea_core::paths::AppPaths::at(&dir)).await.unwrap();
    let q = SubQuery { title: "Sonny Boy".into(), season: Some(1), episode: Some(1), langs: vec!["eng".into()], ..Default::default() };
    let hits = sea_core::subs::search(&core.http, &key, &q).await.unwrap();
    for h in hits.iter().take(5) {
        eprintln!("{} {:>6} {}", h.language, h.downloads, h.release);
    }
    assert!(!hits.is_empty());
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
