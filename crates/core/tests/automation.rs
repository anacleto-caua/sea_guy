use std::collections::HashSet;

use sea_core::automation::{
    is_finished, movie_matches, near_misses, pick_grabs, pick_movie, release_fits, release_matches, title_season,
    FollowTarget,
};
use sea_core::indexers::{rank, IndexerId, SearchResult};
use sea_core::metadata::MediaKind;
use sea_core::parser::parse;
use sea_core::scoring::Profile;

fn result(title: &str, seeders: u32) -> SearchResult {
    let mut r = SearchResult::new(IndexerId::Nyaa, title.to_string());
    r.seeders = Some(seeders);
    r.info_hash = Some(format!("{:040x}", title.len() * 7919 + seeders as usize));
    r.magnet = Some("magnet:?xt=urn:btih:x".into());
    r
}

fn s1() -> FollowTarget {
    FollowTarget {
        media_id: 1,
        titles: vec!["Kaze no Machi".into(), "Town of Wind".into()],
        total_episodes: Some(12),
        finished: false,
    }
}

fn s2() -> FollowTarget {
    FollowTarget {
        media_id: 2,
        titles: vec!["Kaze no Machi 2nd Season".into(), "Town of Wind Season 2".into()],
        total_episodes: Some(12),
        finished: false,
    }
}

#[test]
fn movie_needs_title_and_year() {
    let titles = vec!["Glass Harbor".to_string()];
    let ok = |name: &str| movie_matches(&titles, Some(2019), &parse(name));
    assert!(ok("Glass.Harbor.2019.1080p.WEB-DL.x264-GRP"));
    assert!(ok("Glass Harbor (2020) [1080p] [YTS]"));
    // Sequel / remake years, no year at all, episodes, collections.
    assert!(!ok("Glass.Harbor.2024.1080p.WEB-DL.x264-GRP"));
    assert!(!ok("Glass.Harbor.1080p.WEB-DL.x264-GRP"));
    assert!(!ok("Glass.Harbor.S01E02.2019.1080p.WEB-DL"));
    assert!(!ok("Glass Harbors 2019 1080p BluRay"));
    // An entry without a year only checks the title.
    assert!(movie_matches(&titles, None, &parse("Glass.Harbor.1080p.WEB-DL.x264-GRP")));
}

#[test]
fn picks_the_best_ranked_movie_with_seeders() {
    let titles = vec!["Glass Harbor".to_string()];
    let profile = Profile { min_seeders: 2, ..Profile::default() };
    let results = rank(
        vec![
            result("Glass.Harbor.2019.2160p.WEB-DL.x265-GRP", 0),
            result("Glass.Harbor.2019.1080p.WEB-DL.x264-GRP", 40),
            result("Glass.Harbor.2019.720p.WEB-DL.x264-GRP", 90),
            result("Glass Harbors 2019 1080p BluRay", 300),
        ],
        &profile,
    );
    let g = pick_movie(&titles, Some(2019), &results, &profile).unwrap();
    assert_eq!(g.result.title, "Glass.Harbor.2019.1080p.WEB-DL.x264-GRP");
    assert!(g.episodes.is_empty());
    assert!(pick_movie(&titles, Some(2001), &results, &profile).is_none());
    // Near misses keep loosely similar titles and drop unrelated ones.
    let mut all = results.clone();
    all.push(result("Completely Different Film 2019 1080p", 50));
    let near = near_misses(&titles, &all, 8);
    assert!(near.iter().any(|r| r.title.starts_with("Glass Harbors")));
    assert!(!near.iter().any(|r| r.title.starts_with("Completely")));
}

#[test]
fn finished_statuses() {
    for s in ["FINISHED", "Ended", "Canceled"] {
        assert!(is_finished(Some(s)), "{s}");
    }
    for s in ["RELEASING", "Returning Series", "In Production"] {
        assert!(!is_finished(Some(s)), "{s}");
    }
    assert!(!is_finished(None));
}

#[test]
fn season_from_titles() {
    assert_eq!(title_season("Kaze no Machi 2nd Season"), Some(2));
    assert_eq!(title_season("Town of Wind Season 3"), Some(3));
    assert_eq!(title_season("Show S2"), Some(2));
    assert_eq!(title_season("Kaze no Machi"), None);
    assert_eq!(title_season("Mob Psycho 100"), None);
    assert_eq!((s1().season(), s2().season()), (1, 2));
}

#[test]
fn matches_only_the_right_show_and_season() {
    let ok = |t: &FollowTarget, name: &str| release_matches(t, &parse(name));
    assert!(ok(&s1(), "[GroupA] Kaze no Machi - 05 (1080p) [ABCD1234].mkv"));
    assert!(ok(&s1(), "[GroupB] Town of Wind - 05 [720p]"));
    assert!(ok(&s1(), "Kaze.no.Machi.S01E05.1080p.WEB-DL.x264-GRP"));
    // Sequel releases don't count for season 1 and vice versa.
    assert!(!ok(&s1(), "[GroupA] Kaze no Machi S2 - 05 (1080p)"));
    assert!(ok(&s2(), "[GroupA] Kaze no Machi S2 - 05 (1080p)"));
    assert!(ok(&s2(), "[GroupC] Kaze no Machi 2nd Season - 05 [1080p]"));
    assert!(!ok(&s2(), "[GroupA] Kaze no Machi - 05 (1080p)"));
    // Spin-offs / other shows with overlapping words.
    assert!(!ok(&s1(), "[GroupA] Kaze no Machi Gaiden - 05 (1080p)"));
    assert!(!ok(&s1(), "[GroupA] Yama no Machi - 05 (1080p)"));
}

#[test]
fn picks_one_release_per_missing_episode() {
    let profile = Profile { min_seeders: 2, ..Profile::default() };
    let results = rank(
        vec![
            result("[GroupA] Kaze no Machi - 05 (1080p)", 300),
            result("[GroupB] Kaze no Machi - 05 (720p)", 900),
            result("[GroupA] Kaze no Machi - 06 (1080p)", 120),
            result("[GroupA] Kaze no Machi - 04 (1080p)", 500), // already have it
            result("[GroupA] Kaze no Machi - 07 (1080p)", 1),   // below min seeders
            result("[GroupA] Kaze no Machi - 13 (1080p)", 50),  // beyond total episodes
            result("[GroupA] Kaze no Machi S2 - 01 (1080p)", 999),
            result("[GroupA] Another Show - 05 (1080p)", 999),
        ],
        &profile,
    );
    let have: HashSet<u32> = [1, 2, 3, 4].into();
    let grabs = pick_grabs(&s1(), &results, &have, &profile);
    let got: Vec<(Vec<u32>, String)> = grabs.iter().map(|g| (g.episodes.clone(), g.result.title.clone())).collect();
    assert_eq!(
        got,
        vec![
            (vec![5], "[GroupA] Kaze no Machi - 05 (1080p)".to_string()), // 1080p preferred over more seeders
            (vec![6], "[GroupA] Kaze no Machi - 06 (1080p)".to_string()),
        ]
    );

    // Nothing new → nothing grabbed.
    let all: HashSet<u32> = (1..=12).collect();
    assert!(pick_grabs(&s1(), &results, &all, &profile).is_empty());
}

#[test]
fn finished_show_prefers_a_complete_batch() {
    let profile = Profile::default();
    let finished = FollowTarget { finished: true, ..s1() };
    let results = rank(
        vec![
            result("[GroupA] Kaze no Machi - 01 (1080p)", 50),
            result("[GroupA] Kaze no Machi (01-12) (1080p) [Batch]", 80),
            result("[GroupB] Kaze no Machi (01-06) (1080p)", 300), // partial batch
        ],
        &profile,
    );
    let grabs = pick_grabs(&finished, &results, &HashSet::new(), &profile);
    assert_eq!(grabs.len(), 1);
    assert_eq!(grabs[0].episodes, (1..=12).collect::<Vec<_>>());
    assert!(grabs[0].result.title.contains("(01-12)"));

    // Once some episodes exist, only singles are picked.
    let have: HashSet<u32> = [1].into();
    let grabs = pick_grabs(&finished, &results, &have, &profile);
    assert!(grabs.iter().all(|g| g.episodes.len() == 1));
}

/// Real search, no downloads: shows what would be grabbed for a title.
/// `SEA_FOLLOW="Sousou no Frieren 2nd Season" cargo test -p sea_core --test automation -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_dry_run() {
    let Ok(title) = std::env::var("SEA_FOLLOW") else { return };
    let dir = std::env::temp_dir().join(format!("sea_follow_live_{}", std::process::id()));
    let core = sea_core::Core::start(sea_core::paths::AppPaths::at(&dir)).await.unwrap();
    let resp = sea_core::indexers::search(
        &core.http,
        &title,
        &Profile::default(),
        sea_core::indexers::Scope::Anime,
        sea_core::indexers::Sources::BUILTIN,
    )
    .await;
    let target = FollowTarget { media_id: 0, titles: vec![title.clone()], total_episodes: None, finished: false };
    let grabs = pick_grabs(&target, &resp.results, &HashSet::new(), &Profile::default());
    eprintln!("{} results, would grab {}:", resp.results.len(), grabs.len());
    for g in &grabs {
        eprintln!("  {:?}  {}", g.episodes, g.result.title);
    }
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Real search, no downloads: what "Find & download" would start for a movie.
/// `SEA_MOVIE="Blade Runner|1982" cargo test -p sea_core --test automation live_movie -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_movie_dry_run() {
    let Ok(spec) = std::env::var("SEA_MOVIE") else { return };
    let (title, year) = spec.split_once('|').map_or((spec.as_str(), None), |(t, y)| (t, y.parse().ok()));
    let dir = std::env::temp_dir().join(format!("sea_movie_live_{}", std::process::id()));
    let core = sea_core::Core::start(sea_core::paths::AppPaths::at(&dir)).await.unwrap();
    let profile = Profile::default();
    let resp = sea_core::indexers::search(
        &core.http,
        title,
        &profile,
        sea_core::indexers::Scope::Movies,
        sea_core::indexers::Sources::BUILTIN,
    )
    .await;
    let titles = vec![title.to_string()];
    let pick = pick_movie(&titles, year, &resp.results, &profile);
    eprintln!("{} results; would start: {:?}", resp.results.len(), pick.map(|g| g.result.title));
    for r in near_misses(&titles, &resp.results, 5) {
        eprintln!("  near: {}  ({:?} {:?})", r.title, r.release.title, r.release.year);
    }
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn search_keeps_releases_that_look_like_the_picked_title() {
    let show = vec!["Kaze no Machi 2nd Season".to_string(), "Town of Wind Season 2".to_string()];
    let anime = |name: &str| release_fits(&show, MediaKind::Anime, true, Some(2024), &parse(name));
    assert!(anime("[Grp] Kaze no Machi S2 - 03 [1080p]"));
    assert!(anime("[Grp] Town of Wind S02 [Batch]"));
    assert!(!anime("[Grp] Kaze no Machi - 03 [1080p]"), "season 1 of a per-season entry");
    assert!(!anime("[Grp] Some Other Show - 03"));

    // Cinemeta/TMDB series cover every season.
    let tv = vec!["Glass Harbor".to_string()];
    assert!(release_fits(&tv, MediaKind::Series, false, Some(2019), &parse("Glass.Harbor.S03E02.1080p.WEB-DL-GRP")));

    let movie = vec!["Glass Harbor".to_string()];
    let film = |name: &str| release_fits(&movie, MediaKind::Movie, false, Some(2019), &parse(name));
    assert!(film("Glass.Harbor.2019.1080p.BluRay.x264-GRP"));
    assert!(film("Glass Harbor 1080p WEBRip"), "no year in the name is fine when picking by hand");
    assert!(!film("Glass.Harbor.1987.1080p.BluRay-GRP"), "another film of the same name");
    assert!(!film("Glass.Harbor.S01E01.1080p"));
}

/// Match-first Search, live: titles from the catalogs, then releases for the
/// first one. Searches only.
/// `SEA_TITLE="frieren" SEA_SCOPE=anime cargo test -p sea_core --test automation live_title_search -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_title_search() {
    let Ok(query) = std::env::var("SEA_TITLE") else { return };
    let dir = std::env::temp_dir().join(format!("sea_title_live_{}", std::process::id()));
    let core = sea_core::Core::start(sea_core::paths::AppPaths::at(&dir)).await.unwrap();
    // SEA_SCOPE: anime | tv | movies | all (default).
    let scope = std::env::var("SEA_SCOPE").ok().and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok());
    let hits = core.find_titles(&query, scope.unwrap_or(sea_core::indexers::Scope::All)).await.unwrap();
    for h in hits.iter().take(5) {
        eprintln!("{:?} {} ({:?}) {:?}", h.meta.source, h.meta.title, h.meta.year, h.meta.kind);
    }
    let first = &hits.first().expect("a title").meta;
    let r = core.title_releases(first).await.unwrap();
    eprintln!("{} matches, {} others, errors {:?}", r.matches.len(), r.others.len(), r.errors);
    for x in r.matches.iter().take(8) {
        eprintln!("  + {} (▲{:?})", x.title, x.seeders);
    }
    for x in r.others.iter().take(5) {
        eprintln!("  - {}", x.title);
    }
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
