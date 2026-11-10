use std::path::{Path, PathBuf};

use anyhow::Result;
use sea_core::library::{self, analyze, discover, Matcher};
use sea_core::metadata::{self, anilist, MatchQuery, MediaKind, MediaMeta, MetaSource};
use sea_core::paths::AppPaths;
use sea_core::torrent::{DownloadInfo, DownloadState};
use sea_core::Core;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sea_lib_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn touch(root: &Path, rel: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b"x").unwrap();
}

/// Mirrors the layout of the real ~/media folder.
fn build_library(root: &Path) {
    touch(root, "[Kawaiika-Raws] (2018) FLCL Alternative [BDRip 1920x1080 HEVC FLAC]/[Kawaiika-Raws] FLCL Alternative [BDRip 1920x1080 HEVC FLAC].mkv");
    touch(root, "[Kawaiika-Raws] (2018) FLCL Alternative [BDRip 1920x1080 HEVC FLAC]/[Kawaiika-Raws] FLCL Alternative [BDRip 1920x1080 HEVC FLAC].mka");
    touch(root, "[Kawaiika-Raws] (2018) FLCL Alternative [BDRip 1920x1080 HEVC FLAC]/Bonus/[Kawaiika-Raws] FLCL Alternative M [BDRip 1920x1080 HEVC FLAC].mkv");
    touch(root, "[Reaktor] Perfect Blue [1080p][x265][10-bit][Dual-Audio][5.1]/[Reaktor] Perfect Blue [1080p][x265][10-bit][Dual-Audio][5.1].mkv");
    for i in 1..=3 {
        touch(root, &format!("Chobits/Chobits [1080p;H265] (2002)/Chobits - {i:02}.mkv"));
    }
    touch(root, "Chobits/Chobits [1080p;H265] (2002)/Chobits - Bonus - Recap 8.5.mkv");
    touch(root, "Chobits/Chobits [1080p;H265] (2002)/Chobits - Bonus - Sumomo and Kotoko deliver.mkv");
    touch(root, "FLCL Grunge - 01 ~/[Erai-raws] FLCL Grunge - 01 ~ 03 [1080p][HEVC][Multiple Subtitle]/[Erai-raws] FLCL Grunge - 01 [1080p][E497A0B5].mkv");
    touch(root, "FLCL Grunge - 01 ~/[Erai-raws] FLCL Grunge - 01 ~ 03 [1080p][HEVC][Multiple Subtitle]/[Erai-raws] FLCL Grunge - 02 [1080p][B0D8D2DB].mkv");
    touch(root, "FLCL S05.1080p HMAX WEB-DL DD2.0 H 264-VARYG/FLCL.S05.1080p.HMAX.WEB-DL.DD2.0.H.264-VARYG/FLCL.S05E01.Furu-Bari.1080p.HMAX.WEB-DL.DD2.0.H.264-VARYG.mkv");
    touch(root, "Sonny Boy/Sonny Boy S01 1080p Dual Audio BDRip 10 bits DD x265-EMBER/S01E01-The Island at the Far End of Summer [182288BE].mkv");
    touch(root, "Sonny Boy/Sonny Boy S01 1080p Dual Audio BDRip 10 bits DD x265-EMBER/S01E02-Aliens [495FD6A7].mkv");
    touch(root, "watchtrack/main.py");
    touch(root, "Downloads/partial/thing.mkv");
    touch(root, "Anime/Some Show (2020)/Season 01/Some Show - S01E01 [Grp].mkv");
}

#[test]
fn discovers_and_analyzes_real_layout() {
    let root = tmp("discover");
    build_library(&root);
    let groups = discover(&root);
    let names: Vec<String> = groups.iter().map(|g| g.root.file_name().unwrap().to_string_lossy().into_owned()).collect();
    // watchtrack (no videos) and Downloads are skipped; Anime/ is a container.
    assert_eq!(groups.len(), 7, "{names:?}");
    assert!(names.contains(&"Some Show (2020)".to_string()));
    assert!(!names.iter().any(|n| n == "watchtrack" || n == "Downloads"));

    let by = |n: &str| analyze(groups.iter().find(|g| g.root.file_name().unwrap().to_string_lossy().starts_with(n)).unwrap());

    let a = by("[Kawaiika");
    assert_eq!(a.query.title, "FLCL Alternative");
    assert_eq!(a.query.year, Some(2018));
    assert_eq!(a.episodes.len(), 1, "Bonus/ is an extra");
    assert!(a.query.movie_like);

    let a = by("Chobits");
    assert_eq!((a.query.title.as_str(), a.query.year), ("Chobits", Some(2002)));
    assert_eq!(a.episodes.iter().map(|e| e.number).collect::<Vec<_>>(), vec![1, 2, 3]);
    assert!(!a.query.movie_like);
    // Unnumbered files next to numbered episodes are extras, not dropped.
    let labels: Vec<&str> = a.extras.iter().map(|x| x.label.as_str()).collect();
    assert_eq!(labels, vec!["Bonus - Recap 8.5", "Bonus - Sumomo and Kotoko deliver"]);

    let a = by("FLCL Grunge");
    assert_eq!(a.query.title, "FLCL Grunge");
    assert_eq!(a.episodes.iter().map(|e| e.number).collect::<Vec<_>>(), vec![1, 2]);

    let a = by("FLCL S05");
    assert_eq!((a.query.title.as_str(), a.query.season), ("FLCL", Some(5)));
    assert_eq!((a.episodes[0].season, a.episodes[0].number), (5, 1));

    let a = by("Sonny Boy");
    assert_eq!(a.query.title, "Sonny Boy");
    assert_eq!(a.episodes.iter().map(|e| e.number).collect::<Vec<_>>(), vec![1, 2]);

    let a = by("[Reaktor]");
    assert_eq!(a.query.title, "Perfect Blue");
    assert!(a.query.movie_like);
}

#[test]
fn anilist_parsing_and_matching() {
    let found = anilist::parse_search(include_str!("fixtures/anilist_search.json")).unwrap();
    assert_eq!(found.len(), 3);
    let m = &found[0];
    assert_eq!(m.title, "Kaze no Machi");
    assert_eq!(m.alt_titles, vec!["Town of Wind", "風の町", "KnM"]);
    assert_eq!(m.year, Some(2019));
    assert_eq!(m.description.as_deref(), Some("A synthetic test entry.It has HTML & entities."));
    assert_eq!(found[1].year, Some(2023), "falls back to startDate");
    assert_eq!(found[2].kind, MediaKind::Movie);
    assert_eq!(found[2].cover_url.as_deref(), Some("https://img.example/1003.jpg"));

    let q = |title: &str, season: Option<u32>, movie_like: bool| MatchQuery { title: title.into(), year: None, season, movie_like };
    let (best, s) = metadata::best_match(&q("Kaze no Machi", None, false), &found).unwrap();
    assert_eq!((best.id, s >= metadata::MATCH_THRESHOLD), (1001, true));
    // English title matches too.
    assert_eq!(metadata::best_match(&q("Town of Wind", None, false), &found).unwrap().0.id, 1001);
    // Season 2 prefers the sequel entry.
    assert_eq!(metadata::best_match(&q("Kaze no Machi", Some(2), false), &found).unwrap().0.id, 1002);
    // A single feature file prefers the movie.
    assert_eq!(metadata::best_match(&q("Kaze no Machi Movie", None, true), &found).unwrap().0.id, 1003);
    // Unrelated titles stay below the threshold.
    assert!(metadata::best_match(&q("Completely Different", None, false), &found).unwrap().1 < metadata::MATCH_THRESHOLD);
}

#[test]
fn similarity_basics() {
    assert_eq!(metadata::similarity("FLCL", "flcl"), 1.0);
    assert_eq!(metadata::similarity("Sousou no Frieren", "Sousou no Frieren!"), 1.0);
    assert!(metadata::similarity("Sonny Boy", "Sonny Boy") > 0.99);
    assert!(metadata::similarity("Chobits", "Chobits Movie") > 0.6);
    assert!(metadata::similarity("Chobits", "Perfect Blue") < 0.2);
    assert_eq!(library::safe_name("Re:Zero / Part? 2."), "Re Zero Part 2");
}

/// Matches by exact normalized title against a fixed catalog.
struct FakeMatcher(Vec<MediaMeta>);

impl Matcher for FakeMatcher {
    async fn find(&self, q: &MatchQuery) -> Result<Option<(MediaMeta, f64)>> {
        Ok(metadata::best_match(q, &self.0))
    }
}

fn meta(id: i64, title: &str, kind: MediaKind, year: u32) -> MediaMeta {
    MediaMeta {
        source: MetaSource::Anilist,
        id,
        kind,
        title: title.into(),
        alt_titles: vec![],
        year: Some(year),
        format: Some(if kind == MediaKind::Movie { "MOVIE" } else { "TV" }.into()),
        status: Some("FINISHED".into()),
        episodes: Some(if kind == MediaKind::Movie { 1 } else { 12 }),
        cover_url: None,
        banner_url: None,
        description: None,
    }
}

fn catalog() -> FakeMatcher {
    FakeMatcher(vec![
        meta(1, "Chobits", MediaKind::Anime, 2002),
        meta(2, "Perfect Blue", MediaKind::Movie, 1997),
        meta(3, "Sonny Boy", MediaKind::Anime, 2021),
        meta(4, "FLCL Alternative", MediaKind::Anime, 2018),
        meta(5, "Some Show", MediaKind::Anime, 2020),
    ])
}

#[tokio::test]
async fn scan_is_idempotent_and_respects_manual_matches() {
    let root = tmp("scan");
    let lib = root.join("media");
    build_library(&lib);
    let core = Core::start(AppPaths::at(root.join("data"))).await.unwrap();

    let r = library::scan(&core.db, &lib, &catalog()).await.unwrap();
    assert_eq!(r.groups, 7);
    assert_eq!(r.matched, 5, "{r:?}");
    assert_eq!(r.unmatched, 2, "FLCL Grunge / FLCL S05 aren't in the catalog");

    let all = library::list(&core.db).await.unwrap();
    let chobits = all.iter().find(|m| m.title == "Chobits").unwrap();
    assert_eq!((chobits.available, chobits.extras, chobits.matched), (3, 2, true));
    let d = library::get(&core.db, chobits.id).await.unwrap();
    let extras: Vec<_> = d.episodes.iter().filter(|e| e.season == Some(0)).collect();
    assert_eq!(extras.len(), 2);
    assert_eq!(d.episodes.last().unwrap().label.as_deref(), Some("Bonus - Sumomo and Kotoko deliver"), "extras sort last");

    // One unnumbered file of a 12-episode show is a compilation, not "episode 1".
    let alt = all.iter().find(|m| m.title == "FLCL Alternative").unwrap();
    assert_eq!((alt.available, alt.extras), (0, 1));

    // Rescan changes nothing.
    library::scan(&core.db, &lib, &catalog()).await.unwrap();
    assert_eq!(library::list(&core.db).await.unwrap().len(), all.len());

    // Manually fix an unmatched entry; a rescan keeps it.
    let grunge = all.iter().find(|m| m.title == "FLCL Grunge").unwrap();
    let fixed = library::assign_meta(&core.db, grunge.id, &meta(77, "FLCL Grunge", MediaKind::Anime, 2023), true).await.unwrap();
    library::scan(&core.db, &lib, &catalog()).await.unwrap();
    let d = library::get(&core.db, fixed).await.unwrap();
    assert_eq!((d.anilist_id, d.manual_match, d.episodes.len()), (Some(77), true, 2));

    // Deleting a file clears its path but keeps the episode row.
    std::fs::remove_file(lib.join("Chobits/Chobits [1080p;H265] (2002)/Chobits - 03.mkv")).unwrap();
    library::scan(&core.db, &lib, &catalog()).await.unwrap();
    let d = library::get(&core.db, chobits.id).await.unwrap();
    assert_eq!(d.episodes.len(), 5);
    assert!(d.episodes[2].file_path.is_none());

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}

/// Fixing a match onto an entry that already exists merges the two; an
/// episode both have keeps the watch history of either.
#[tokio::test]
async fn merging_entries_keeps_watch_history() {
    let root = tmp("merge");
    let core = Core::start(AppPaths::at(root.join("data"))).await.unwrap();
    let target = library::upsert_meta(&core.db, &meta(1, "Chobits", MediaKind::Anime, 2002), None).await.unwrap();
    let stray: i64 = sqlx::query_scalar("INSERT INTO media (kind, title) VALUES ('anime', 'chobits?') RETURNING id")
        .fetch_one(&core.db)
        .await
        .unwrap();
    for (media, number, watched) in [(target, 1, false), (stray, 1, true), (stray, 2, true)] {
        sqlx::query("INSERT INTO episodes (media_id, season, number, watched) VALUES (?, 1, ?, ?)")
            .bind(media)
            .bind(number)
            .bind(watched)
            .execute(&core.db)
            .await
            .unwrap();
    }
    let merged = library::assign_meta(&core.db, stray, &meta(1, "Chobits", MediaKind::Anime, 2002), true).await.unwrap();
    assert_eq!(merged, target);
    let d = library::get(&core.db, target).await.unwrap();
    assert_eq!(d.episodes.iter().map(|e| (e.number, e.watched)).collect::<Vec<_>>(), vec![(1, true), (2, true)]);

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn imports_finished_download_with_hardlinks_and_sidecars() {
    let root = tmp("import");
    let lib = root.join("media");
    let dl = lib.join("Downloads");
    let torrent_dir = dl.join("[Grp] Sonny Boy (01-02) [1080p]");
    touch(&torrent_dir, "[Grp] Sonny Boy - 01 [1080p].mkv");
    touch(&torrent_dir, "[Grp] Sonny Boy - 01 [1080p].eng.ass");
    touch(&torrent_dir, "[Grp] Sonny Boy - 02 [1080p].mkv");
    touch(&torrent_dir, "Extras/[Grp] Sonny Boy NCOP.mkv");

    let core = Core::start(AppPaths::at(root.join("data"))).await.unwrap();
    let hash = "a".repeat(40);
    sqlx::query("INSERT INTO downloads (release_name, magnet, info_hash) VALUES (?, 'magnet:', ?)")
        .bind("[Grp] Sonny Boy (01-02) [1080p]")
        .bind(&hash)
        .execute(&core.db)
        .await
        .unwrap();
    // librqbit gives a multi-file torrent its own folder as output folder.
    let d = DownloadInfo {
        info_hash: hash.clone(),
        name: "[Grp] Sonny Boy (01-02) [1080p]".into(),
        state: DownloadState::Seeding,
        progress: 1.0,
        total_bytes: 3,
        done_bytes: 3,
        path: torrent_dir.to_string_lossy().into_owned(),
        content_path: torrent_dir.to_string_lossy().into_owned(),
        ..Default::default()
    };

    let res = library::import_finished(&core.db, &lib, std::slice::from_ref(&d), &catalog()).await.unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!((res[0].files, res[0].error.as_deref()), (2, None));

    let season = lib.join("Anime/Sonny Boy (2021)/Season 01");
    assert!(season.join("Sonny Boy - S01E01 [Grp].mkv").exists());
    assert!(season.join("Sonny Boy - S01E01 [Grp].eng.ass").exists(), "subtitle sidecar follows the video");
    assert!(season.join("Sonny Boy - S01E02 [Grp].mkv").exists());
    // The torrent's own files are untouched so it keeps seeding.
    assert!(torrent_dir.join("[Grp] Sonny Boy - 01 [1080p].mkv").exists());

    let detail = library::get(&core.db, res[0].media_id.unwrap()).await.unwrap();
    assert_eq!((detail.anilist_id, detail.episodes.len()), (Some(3), 2));

    // Already imported: nothing happens the second time.
    assert!(library::import_finished(&core.db, &lib, &[d], &catalog()).await.unwrap().is_empty());

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn import_uses_the_followed_show_without_guessing() {
    let root = tmp("import_known");
    let lib = root.join("media");
    let dl = lib.join("Downloads");
    // Release name the matcher would never recognize.
    touch(&dl, "[Grp] KnM S2 - 04 [1080p].mkv");

    let core = Core::start(AppPaths::at(root.join("data"))).await.unwrap();
    let media_id = library::upsert_meta(&core.db, &meta(42, "Kaze no Machi 2nd Season", MediaKind::Anime, 2023), None)
        .await
        .unwrap();
    let hash = "b".repeat(40);
    sqlx::query("INSERT INTO downloads (release_name, magnet, info_hash, media_id) VALUES (?, 'magnet:', ?, ?)")
        .bind("[Grp] KnM S2 - 04 [1080p]")
        .bind(&hash)
        .bind(media_id)
        .execute(&core.db)
        .await
        .unwrap();
    let d = DownloadInfo {
        info_hash: hash,
        name: "[Grp] KnM S2 - 04 [1080p].mkv".into(),
        state: DownloadState::Seeding,
        progress: 1.0,
        total_bytes: 1,
        done_bytes: 1,
        path: dl.to_string_lossy().into_owned(),
        content_path: dl.join("[Grp] KnM S2 - 04 [1080p].mkv").to_string_lossy().into_owned(),
        ..Default::default()
    };

    let res = library::import_finished(&core.db, &lib, &[d], &FakeMatcher(vec![])).await.unwrap();
    assert_eq!((res[0].media_id, res[0].error.as_deref()), (Some(media_id), None));
    assert!(lib.join("Anime/Kaze no Machi 2nd Season (2023)/Season 02/Kaze no Machi 2nd Season - S02E04 [Grp].mkv").exists());
    let detail = library::get(&core.db, media_id).await.unwrap();
    assert_eq!(detail.episodes.iter().map(|e| e.number).collect::<Vec<_>>(), vec![4]);

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}

/// Scan a real folder (read-only) into a throwaway database:
/// `SEA_LIBRARY=C:\path\to\media cargo test -p sea_core --test library -- --ignored live_scan --nocapture`
#[tokio::test]
#[ignore]
async fn live_scan() {
    let Ok(dir) = std::env::var("SEA_LIBRARY") else { return };
    let root = tmp("live_scan");
    let core = Core::start(AppPaths::at(root.join("data"))).await.unwrap();
    let m = library::OnlineMatcher { http: &core.http, tmdb_key: None };
    let r = library::scan(&core.db, Path::new(&dir), &m).await.unwrap();
    eprintln!("{r:?}");
    for s in library::list(&core.db).await.unwrap() {
        eprintln!("{:<28} {:?} {:<6} files={}/{:?} extras={} matched={}", s.title, s.year, s.format.unwrap_or_default(), s.available, s.total_episodes, s.extras, s.matched);
    }
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}

/// Real AniList lookups for the real folder names.
/// `cargo test -p sea_core --test library -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_anilist_matches() {
    let root = tmp("live");
    let core = Core::start(AppPaths::at(root.join("data"))).await.unwrap();
    let m = library::OnlineMatcher { http: &core.http, tmdb_key: None };
    for (title, year, movie_like) in [
        ("FLCL Alternative", Some(2018), true),
        ("Perfect Blue", None, true),
        ("Chobits", Some(2002), false),
        ("Sonny Boy", None, false),
        ("FLCL Grunge", None, false),
    ] {
        let q = MatchQuery { title: title.into(), year, season: None, movie_like };
        let (best, score) = m.find(&q).await.unwrap().unwrap();
        eprintln!("{title:<20} -> {:<30} #{:<7} {:?} {:.2}", best.title, best.id, best.year, score);
        assert!(score >= metadata::MATCH_THRESHOLD, "{title} matched {} only at {score:.2}", best.title);
    }
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn finds_only_files_imported_from_a_download() {
    let root = tmp("copies");
    let torrent_dir = root.join("Downloads/[Grp] Show (01-02)");
    touch(&torrent_dir, "[Grp] Show - 01.mkv");
    touch(&torrent_dir, "[Grp] Show - 01.ass");
    std::fs::write(torrent_dir.join("[Grp] Show - 02.mkv"), b"two").unwrap();
    let season = root.join("Anime/Show/Season 01");
    std::fs::create_dir_all(&season).unwrap();
    // Episode 1 hardlinked, episode 2 copied (another volume), episode 3 the user's own.
    std::fs::hard_link(torrent_dir.join("[Grp] Show - 01.mkv"), season.join("Show - S01E01.mkv")).unwrap();
    std::fs::hard_link(torrent_dir.join("[Grp] Show - 01.ass"), season.join("Show - S01E01.ass")).unwrap();
    std::fs::copy(torrent_dir.join("[Grp] Show - 02.mkv"), season.join("Show - S01E02.mkv")).unwrap();
    std::fs::write(season.join("Show - S01E03.mkv"), b"mine!").unwrap();
    touch(&season, "Show - S01E03.ass"); // same size and extension as the torrent's subtitle

    let videos: Vec<PathBuf> = (1..=3).map(|n| season.join(format!("Show - S01E0{n}.mkv"))).collect();
    let mut found = library::imported_copies(&torrent_dir, &videos);
    found.sort();
    let mut want = vec![season.join("Show - S01E01.ass"), season.join("Show - S01E01.mkv"), season.join("Show - S01E02.mkv")];
    want.sort();
    assert_eq!(found, want);

    for f in &found {
        std::fs::remove_file(f).unwrap();
        library::remove_empty_parents(f, &root);
    }
    assert!(season.join("Show - S01E03.mkv").exists(), "the user's file stays, and so does its folder");

    std::fs::remove_file(season.join("Show - S01E03.mkv")).unwrap();
    std::fs::remove_file(season.join("Show - S01E03.ass")).unwrap();
    library::remove_empty_parents(&season.join("Show - S01E03.mkv"), &root);
    assert!(!root.join("Anime").exists(), "emptied folders go");
    assert!(root.exists(), "the library root is never removed");
    let _ = std::fs::remove_dir_all(&root);
}
