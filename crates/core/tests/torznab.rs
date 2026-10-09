use sea_core::indexers::torznab::{parse, search_url};
use sea_core::indexers::{rank, IndexerId, Scope, TorznabIndexer};
use sea_core::scoring::Profile;

const FEED: &str = include_str!("fixtures/torznab.xml");

#[test]
fn parses_torznab_items() {
    let r = parse(FEED, "MyJackett").unwrap();
    assert_eq!(r.len(), 2);

    let a = &r[0];
    assert_eq!((a.indexer, a.indexer_name.as_str()), (IndexerId::Torznab, "MyJackett"));
    assert_eq!(a.torrent_url.as_deref(), Some("http://indexer.example/dl/1.torrent"));
    assert_eq!(a.magnet, None);
    assert_eq!(a.info_hash.as_deref(), Some("dddddddddddddddddddddddddddddddddddddddd"));
    assert_eq!((a.seeders, a.leechers), (Some(250), Some(20)), "leechers = peers - seeders");
    assert_eq!(a.size_bytes, Some(8 * 1024 * 1024 * 1024));
    assert_eq!(a.page_url.as_deref(), Some("http://indexer.example/details/1"));
    assert_eq!((a.release.title.as_str(), a.release.year), ("Some Movie", Some(2019)));

    // Magnet in <link>: hash comes from the magnet, no .torrent URL.
    let b = &r[1];
    assert!(b.magnet.as_deref().unwrap().starts_with("magnet:"));
    assert_eq!(b.torrent_url, None);
    assert_eq!(b.info_hash.as_deref(), Some("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"));
    assert_eq!(b.size_bytes, Some(60 * 1024 * 1024 * 1024));
    assert_eq!(b.leechers, Some(3));
}

#[test]
fn reports_indexer_errors() {
    let err = parse(r#"<?xml version="1.0"?><error code="100" description="Invalid API Key"/>"#, "x").unwrap_err();
    assert!(err.to_string().contains("Invalid API Key"), "{err}");
}

#[test]
fn builds_urls_and_categories() {
    let ix = TorznabIndexer {
        name: "j".into(),
        url: "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/".into(),
        api_key: "k&y".into(),
        ..Default::default()
    };
    assert_eq!(
        search_url(&ix, "some movie", &ix.categories_for(Scope::Movies)),
        "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/?apikey=k%26y&t=search&q=some%20movie&cat=2000"
    );
    // URL that already has a query string; "All" means no category filter.
    let ix = TorznabIndexer { url: "http://host/api?x=1".into(), api_key: "k".into(), ..Default::default() };
    assert_eq!(search_url(&ix, "q", &ix.categories_for(Scope::All)), "http://host/api?x=1&apikey=k&t=search&q=q");
    assert_eq!(ix.categories_for(Scope::Anime), vec![5070]);
}

#[test]
fn movie_profile_caps_size() {
    let results = parse(FEED, "x").unwrap();
    // Default movie profile: 15 GiB cap hides the 60 GiB remux.
    let ranked = rank(results.clone(), &Profile::movies());
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].release.resolution, Some(1080));
    // No cap: both shown.
    assert_eq!(rank(results, &Profile::default()).len(), 2);
}
