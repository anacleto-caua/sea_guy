use std::collections::HashSet;

use sea_core::automation::{pick_grabs, release_matches, title_season, FollowTarget};
use sea_core::indexers::{rank, IndexerId, SearchResult};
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
