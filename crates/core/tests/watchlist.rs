use anyhow::Result;
use sea_core::indexers::Scope;
use sea_core::library::{self, Matcher};
use sea_core::metadata::{self, cinemeta, MatchQuery, MediaKind, MediaMeta, MetaSource};
use sea_core::paths::AppPaths;
use sea_core::watchlist::{self, SaveRequest};
use sea_core::Core;

#[test]
fn cinemeta_search_and_meta() {
    let search = r#"{"query":"x","metas":[
      {"id":"tt0213847","imdb_id":"tt0213847","type":"movie","name":"Some Film","poster":"https://img.example/p.jpg","background":"https://img.example/b.jpg","releaseInfo":"2000"},
      {"id":"kitsu:1","type":"movie","name":"No imdb id"}
    ]}"#;
    let r = cinemeta::parse_search(search, MediaKind::Movie).unwrap();
    assert_eq!(r.len(), 1, "entries without an IMDb id are skipped");
    assert_eq!((r[0].source, r[0].id, r[0].year, r[0].kind), (MetaSource::Imdb, 213847, Some(2000), MediaKind::Movie));
    assert_eq!(cinemeta::imdb_tt(213847), "tt0213847");
    assert_eq!(cinemeta::imdb_tt(23131942), "tt23131942");

    let meta = r#"{"meta":{"id":"tt0000042","imdb_id":"tt0000042","type":"series","name":"Some Series","releaseInfo":"2019-",
      "description":"A synthetic series.","videos":[{"season":0,"episode":1},{"season":1,"episode":1},{"season":1,"episode":2}]}}"#;
    let m = cinemeta::parse_meta(meta, MediaKind::Series).unwrap();
    assert_eq!((m.kind, m.episodes, m.status.as_deref()), (MediaKind::Series, Some(2), Some("RELEASING")));
    assert_eq!(m.description.as_deref(), Some("A synthetic series."));
}

#[test]
fn accents_dont_break_matching() {
    assert_eq!(metadata::similarity("Malèna", "Malena"), 1.0);
    assert_eq!(metadata::similarity("Amélie", "AMELIE"), 1.0);
}

#[test]
fn release_names_become_match_queries() {
    let q = watchlist::match_query("Some.Film.2010.1080p.BluRay.x264-GRP", Scope::All);
    assert_eq!((q.title.as_str(), q.year, q.movie_like), ("Some Film", Some(2010), true));
    let q = watchlist::match_query("[Grp] Some Show - 05 [1080p]", Scope::All);
    assert_eq!((q.title.as_str(), q.movie_like), ("Some Show", false));
}

struct Fake(Vec<MediaMeta>);

impl Matcher for Fake {
    async fn find(&self, q: &MatchQuery) -> Result<Option<(MediaMeta, f64)>> {
        Ok(metadata::best_match(q, &self.0))
    }
}

fn film() -> MediaMeta {
    MediaMeta {
        source: MetaSource::Imdb,
        id: 42,
        kind: MediaKind::Movie,
        title: "Some Film".into(),
        alt_titles: vec![],
        year: Some(2010),
        format: Some("MOVIE".into()),
        status: None,
        episodes: Some(1),
        cover_url: None,
        banner_url: None,
        description: None,
    }
}

fn req(title: &str, link: &str) -> SaveRequest {
    SaveRequest {
        title: title.into(),
        magnet: Some(link.into()),
        torrent_url: None,
        size_bytes: Some(1000),
        seeders: Some(5),
        indexer_name: "test".into(),
    }
}

#[tokio::test]
async fn save_for_later_files_under_the_matched_title() {
    let dir = std::env::temp_dir().join(format!("sea_watchlist_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    let cat = Fake(vec![film()]);

    let a = watchlist::save(&core.db, &req("Some.Film.2010.1080p.BluRay-GRP", "magnet:?a"), Scope::Movies, &cat).await.unwrap();
    let b = watchlist::save(&core.db, &req("Some Film (2010) [720p] [YTS]", "magnet:?b"), Scope::Movies, &cat).await.unwrap();
    assert_eq!(a, b, "both releases go to the same entry");
    // Saving the same link twice doesn't duplicate it.
    watchlist::save(&core.db, &req("Some.Film.2010.1080p.BluRay-GRP", "magnet:?a"), Scope::Movies, &cat).await.unwrap();

    let list = library::list(&core.db).await.unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].watchlist && list[0].matched);
    assert_eq!(list[0].saved_releases, 2);
    let d = library::get(&core.db, a).await.unwrap();
    assert_eq!((d.imdb_id, d.saved.len()), (Some(42), 2));

    // Unmatched titles still land somewhere, once.
    let x = watchlist::save(&core.db, &req("Unknown Thing 1999 1080p", "magnet:?x"), Scope::Movies, &cat).await.unwrap();
    let y = watchlist::save(&core.db, &req("Unknown Thing 1999 720p", "magnet:?y"), Scope::Movies, &cat).await.unwrap();
    assert_eq!(x, y);

    // Taking an entry that only existed for the list off it hides it; the record stays.
    core.set_watch_later(x, false).await.unwrap();
    assert!(!library::list(&core.db).await.unwrap().iter().any(|m| m.id == x));
    assert!(library::get(&core.db, x).await.unwrap().saved.is_empty());
    core.remove_saved(d.saved[0].id).await.unwrap();
    assert_eq!(library::get(&core.db, a).await.unwrap().saved.len(), 1);

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keyless movie matching through Cinemeta:
/// `cargo test -p sea_core --test watchlist -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_cinemeta_matches() {
    let dir = std::env::temp_dir().join(format!("sea_cinemeta_live_{}", std::process::id()));
    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    let matcher = library::OnlineMatcher { http: &core.http, tmdb_key: None };
    for (name, want) in [("Malèna (2000) [BluRay] [1080p] [YTS.AM]", 213847), ("D.E.B.S. (2004) [1080p] [WEBRip] [5.1] [YTS.MX]", 367631)] {
        let q = watchlist::match_query(name, Scope::Movies);
        let (m, score) = matcher.find(&q).await.unwrap().expect("a candidate");
        eprintln!("{name} -> {} ({:?}) imdb {} score {score:.2} desc {}", m.title, m.year, m.id, m.description.is_some());
        assert_eq!((m.source, m.id), (MetaSource::Imdb, want));
        assert!(score >= metadata::MATCH_THRESHOLD);
    }
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
