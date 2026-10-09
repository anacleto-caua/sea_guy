use sea_core::indexers::{animetosho, merge, nyaa, rank, IndexerId};
use sea_core::parser::Episodes;
use sea_core::scoring::Profile;

const NYAA: &str = include_str!("fixtures/nyaa.xml");
const TOSHO: &str = include_str!("fixtures/animetosho.json");

#[test]
fn parses_nyaa_rss() {
    let r = nyaa::parse_rss(NYAA).unwrap();
    assert_eq!(r.len(), 2);
    let a = &r[0];
    assert_eq!(a.indexer, IndexerId::Nyaa);
    assert_eq!(a.seeders, Some(412));
    assert_eq!(a.leechers, Some(17));
    assert_eq!(a.info_hash.as_deref(), Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
    assert!(a.magnet.as_deref().unwrap().starts_with("magnet:?xt=urn:btih:aaaa"));
    assert_eq!(a.size_bytes, Some((1.4 * 1024.0 * 1024.0 * 1024.0) as u64));
    assert_eq!(a.page_url.as_deref(), Some("https://nyaa.si/view/1000001"));
    assert_eq!(a.published, Some(1791473462));
    assert_eq!(a.release.title, "Some Show");
    assert_eq!(a.release.episodes, Some(Episodes::Single(5)));
}

#[test]
fn parses_animetosho_json() {
    let r = animetosho::parse_json(TOSHO).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].seeders, Some(500));
    assert_eq!(r[0].info_hash.as_deref(), Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
    // Hash recovered from the magnet when the field is null.
    assert_eq!(r[1].info_hash.as_deref(), Some("cccccccccccccccccccccccccccccccccccccccc"));
    assert_eq!(r[1].seeders, None);
}

#[test]
fn merges_mirrors_and_ranks() {
    let merged = merge(vec![nyaa::parse_rss(NYAA).unwrap(), animetosho::parse_json(TOSHO).unwrap()]);
    // The 1080p release appears on both; it's kept once with the higher seeder count.
    assert_eq!(merged.len(), 3);
    let a = merged.iter().find(|r| r.info_hash.as_deref() == Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")).unwrap();
    assert_eq!(a.indexer, IndexerId::Nyaa);
    assert_eq!(a.seeders, Some(500));

    let ranked = rank(merged.clone(), &Profile::default());
    assert_eq!(ranked[0].release.resolution, Some(1080));

    // Preferring dual audio + a group lifts the 720p release to the top.
    let p = Profile { prefer_dual_audio: true, preferred_groups: vec!["groupb".into()], ..Profile::default() };
    assert_eq!(rank(merged.clone(), &p)[0].release.group.as_deref(), Some("GroupB"));

    // Blocked groups disappear.
    let p = Profile { blocked_groups: vec!["GroupA".into()], ..Profile::default() };
    assert!(rank(merged, &p).iter().all(|r| r.release.group.as_deref() != Some("GroupA")));
}

#[test]
fn nyaa_sizes() {
    assert_eq!(nyaa::parse_size("512.5 MiB"), Some(537_395_200));
    assert_eq!(nyaa::parse_size("10 KiB"), Some(10_240));
    assert_eq!(nyaa::parse_size("junk"), None);
}

/// Hits the real sites: `cargo test -p sea_core -- --ignored live`
#[tokio::test]
#[ignore]
async fn live_search() {
    let dir = std::env::temp_dir().join(format!("sea_core_live_{}", std::process::id()));
    let core = sea_core::Core::start(sea_core::paths::AppPaths::at(&dir)).await.unwrap();
    let resp = core.search("frieren 1080p", sea_core::indexers::Scope::Anime).await.unwrap();
    for e in &resp.errors {
        eprintln!("indexer error: {:?}: {}", e.indexer, e.message);
    }
    for r in resp.results.iter().take(10) {
        eprintln!("{:>4} {:>5}  {}", r.score, r.seeders.unwrap_or(0), r.title);
    }
    assert!(!resp.results.is_empty());
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
