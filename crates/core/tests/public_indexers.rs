use sea_core::indexers::public::{
    apibay_category, knaben_categories, parse_apibay, parse_bitsearch, parse_knaben, parse_torrents_csv, parse_yts,
};
use sea_core::indexers::{merge, IndexerId, Scope, SearchResult};
use sea_core::parser::{Source, VideoCodec};

const HASH_A: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn yts_builds_parseable_names() {
    let json = format!(
        r#"{{"status":"ok","data":{{"movie_count":1,"movies":[{{"title":"Some Movie","year":2010,"url":"https://yts.example/movies/some-movie",
        "torrents":[
          {{"hash":"{HASH_A}","quality":"1080p","type":"bluray","video_codec":"x265","seeds":120,"peers":8,"size_bytes":2000000000,"date_uploaded_unix":1446333277}},
          {{"hash":"{HASH_B}","quality":"720p","type":"web","video_codec":"x264","seeds":30,"peers":2,"size_bytes":900000000}}
        ]}}]}}}}"#
    );
    let r = parse_yts(&json).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].title, "Some Movie 2010 1080p BluRay x265-YTS");
    let rel = &r[0].release;
    assert_eq!((rel.title.as_str(), rel.year, rel.resolution), ("Some Movie", Some(2010), Some(1080)));
    assert_eq!((rel.source, rel.video_codec, rel.group.as_deref()), (Some(Source::BluRay), Some(VideoCodec::Hevc), Some("YTS")));
    assert_eq!(r[0].info_hash.as_deref(), Some(&*HASH_A.to_lowercase()));
    assert!(r[0].magnet.as_deref().unwrap().contains("tracker.opentrackr.org"));
    assert_eq!((r[0].seeders, r[0].leechers, r[0].published), (Some(120), Some(8), Some(1446333277)));
    assert_eq!(r[1].release.source, Some(Source::Web));

    // No matches: "movies" is simply absent.
    assert!(parse_yts(r#"{"status":"ok","data":{"movie_count":0,"limit":20,"page_number":1}}"#).unwrap().is_empty());
}

#[test]
fn apibay_parses_and_skips_placeholder() {
    let json = format!(
        r#"[{{"id":"123","name":"Some.Movie.2010.1080p.BluRay.x264-GRP","info_hash":"{HASH_A}","leechers":"34","seeders":"357","size":"2856864048","num_files":"4","username":"u","added":"1720360732","status":"vip","category":"207","imdb":"tt0000001"}}]"#
    );
    let r = parse_apibay(&json).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].indexer, IndexerId::Apibay);
    assert_eq!((r[0].seeders, r[0].leechers, r[0].size_bytes), (Some(357), Some(34), Some(2856864048)));
    assert_eq!(r[0].page_url.as_deref(), Some("https://thepiratebay.org/description.php?id=123"));
    assert_eq!(r[0].release.year, Some(2010));

    let none = r#"[{"id":"0","name":"No results returned","info_hash":"0000000000000000000000000000000000000000","leechers":"0","seeders":"0","num_files":"0","size":"0","username":"","added":"0","status":"member","category":"0","imdb":"","total_found":"1"}]"#;
    assert!(parse_apibay(none).unwrap().is_empty());
    assert_eq!((apibay_category(Scope::Movies), apibay_category(Scope::All)), (200, 0));
}

#[test]
fn knaben_uses_magnet_or_hash() {
    let json = format!(
        r#"{{"hits":[
          {{"title":"Some Movie 2010 1080p WEB-DL","hash":null,"magnetUrl":"magnet:?xt=urn:btih:{HASH_A}&dn=x","bytes":1000,"seeders":50,"peers":5,"date":"2026-10-08T04:08:17+00:00","details":"https://site.example/1","tracker":"1337x"}},
          {{"title":"Some Movie 2010 720p","hash":"{HASH_B}","magnetUrl":null,"bytes":500,"seeders":4,"peers":1,"date":null,"details":null,"tracker":null}}
        ],"max_score":1,"total":{{"value":2}}}}"#
    );
    let r = parse_knaben(&json).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].indexer_name, "knaben/1337x");
    assert_eq!(r[0].info_hash.as_deref(), Some(&*HASH_A.to_lowercase()));
    assert_eq!(r[0].published, Some(1791432497)); // 2026-10-08T04:08:17Z
    assert_eq!((r[1].indexer_name.as_str(), r[1].info_hash.as_deref()), ("knaben", Some(HASH_B)));
    assert!(r[1].magnet.is_some(), "magnet built from the bare hash");
    assert_eq!(knaben_categories(Scope::Movies), vec![3000000]);
    assert!(knaben_categories(Scope::All).is_empty());
}

#[test]
fn bitsearch_and_torrents_csv() {
    let bs = format!(
        r#"{{"success":true,"query":"q","results":[{{"id":"abc","infohash":"{HASH_A}","title":"Some.Movie.2010.2160p.WEB-DL.x265-GRP","size":7000000000,"category":1,"subCategory":2,"seeders":116,"leechers":27,"downloads":0,"verified":false,"updatedAt":"2026-10-08T18:30:01.751Z"}}],"pagination":{{}},"took":3}}"#
    );
    let r = parse_bitsearch(&bs).unwrap();
    assert_eq!((r[0].indexer, r[0].release.resolution), (IndexerId::BitSearch, Some(2160)));
    assert_eq!(r[0].page_url.as_deref(), Some("https://bitsearch.to/torrent/abc"));
    assert!(r[0].published.is_some());

    let tc = format!(
        r#"{{"torrents":[{{"infohash":"{HASH_B}","name":"Some Movie (2010)","size_bytes":1395864371,"created_unix":1549039793,"seeders":242,"leechers":38,"completed":17611,"scraped_date":1789910280,"id":4294}}],"next":null}}"#
    );
    let r = parse_torrents_csv(&tc).unwrap();
    assert_eq!((r[0].indexer, r[0].seeders, r[0].published), (IndexerId::TorrentsCsv, Some(242), Some(1549039793)));
    assert_eq!(r[0].release.year, Some(2010));
}

#[test]
fn same_torrent_from_many_sites_is_merged() {
    let a = parse_apibay(&format!(
        r#"[{{"id":"1","name":"Some.Movie.2010.1080p","info_hash":"{HASH_A}","leechers":"1","seeders":"10","size":"5","username":"","added":"0","status":"","category":"207","imdb":""}}]"#
    ))
    .unwrap();
    let b = parse_bitsearch(&format!(
        r#"{{"results":[{{"id":"x","infohash":"{HASH_A}","title":"Some.Movie.2010.1080p","size":5,"seeders":90,"leechers":3}}]}}"#
    ))
    .unwrap();
    let merged = merge(vec![a, b]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].seeders, Some(90), "keeps the higher seeder count");
}

#[test]
fn flags_releases_that_ship_without_subtitles() {
    use sea_core::indexers::likely_no_subs;
    assert!(likely_no_subs(IndexerId::Yts, "A Film (2000) [1080p] [BluRay]"));
    assert!(likely_no_subs(IndexerId::Apibay, "A Film (2000) [1080p] [BluRay] [YTS.MX]"));
    assert!(likely_no_subs(IndexerId::Knaben, "A.Film.2000.720p.BluRay.x264-YIFY"));
    assert!(likely_no_subs(IndexerId::Nyaa, "[Ohys-Raws] Some Show - 03 (BS11 1280x720 x264 AAC).mp4"));
    // A sub hint wins; names that don't say stay unflagged.
    assert!(!likely_no_subs(IndexerId::Knaben, "A Film (2000) [YTS] Hardsub ENG"));
    assert!(!likely_no_subs(IndexerId::Apibay, "A.Film.2000.1080p.BluRay.x264-GRP"));
    assert!(!likely_no_subs(IndexerId::Nyaa, "[SubGroup] Some Show - 03 [1080p].mkv"));
    assert!(likely_no_subs(IndexerId::Nyaa, "Some Show - 03 RAW 1080p"));
    assert!(!likely_no_subs(IndexerId::Nyaa, "[Erai-raws] Some Show - 03 [1080p][Multiple Subtitle]"));
    assert!(!likely_no_subs(IndexerId::Nyaa, "[Erai-raws] Some Show - 03 [1080p]"));
    // "Rawlings" isn't RAW.
    assert!(!likely_no_subs(IndexerId::Apibay, "Rawlings.2001.1080p.WEB-DL"));

    // Merging keeps the flag even if the kept copy's name doesn't say it.
    let mut a = SearchResult::new(IndexerId::Apibay, "A.Film.2000.1080p".into());
    a.info_hash = Some("h".into());
    let mut b = SearchResult::new(IndexerId::Yts, "A Film (2000) [1080p]".into());
    b.info_hash = Some("h".into());
    assert!(merge(vec![vec![a], vec![b]])[0].no_subs);
}

#[test]
fn scopes_pick_the_right_sources() {
    use IndexerId::*;
    let for_scope = |s: Scope| IndexerId::BUILTIN.into_iter().filter(|i| i.serves(s)).collect::<Vec<_>>();
    assert_eq!(for_scope(Scope::Anime), vec![Nyaa, AnimeTosho, Knaben]);
    assert_eq!(for_scope(Scope::Movies), vec![Yts, Apibay, Knaben, BitSearch, TorrentsCsv]);
    assert_eq!(for_scope(Scope::Tv), vec![Apibay, Knaben, BitSearch, TorrentsCsv]);
    assert_eq!(for_scope(Scope::All).len(), 7);
}

/// Hits every movie source for real:
/// `cargo test -p sea_core --test public_indexers -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_movie_search() {
    use sea_core::indexers::{search, Sources};
    let dir = std::env::temp_dir().join(format!("sea_public_live_{}", std::process::id()));
    let core = sea_core::Core::start(sea_core::paths::AppPaths::at(&dir)).await.unwrap();
    let resp = search(&core.http, "inception 2010", &sea_core::scoring::Profile::movies(), Scope::Movies, Sources::BUILTIN).await;
    for e in &resp.errors {
        eprintln!("ERROR {}: {}", e.indexer, e.message);
    }
    let mut per_source: std::collections::BTreeMap<String, usize> = Default::default();
    for r in &resp.results {
        *per_source.entry(r.indexer.default_name().to_string()).or_default() += 1;
    }
    eprintln!("{} results after merge, per source: {per_source:?}", resp.results.len());
    for r in resp.results.iter().take(8) {
        eprintln!("{:>4} {:>5}  {:<14} {}", r.score, r.seeders.unwrap_or(0), r.indexer_name, r.title);
    }
    assert!(resp.errors.is_empty(), "some sources failed");
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
