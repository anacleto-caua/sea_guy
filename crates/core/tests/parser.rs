use sea_core::parser::{parse, AudioCodec as A, Episodes as E, Source, VideoCodec as V};

#[test]
fn local_library_names() {
    let r = parse("[Kawaiika-Raws] (2018) FLCL Alternative [BDRip 1920x1080 HEVC FLAC]");
    assert_eq!(r.title, "FLCL Alternative");
    assert_eq!(r.group.as_deref(), Some("Kawaiika-Raws"));
    assert_eq!(r.year, Some(2018));
    assert_eq!(r.resolution, Some(1080));
    assert_eq!(r.source, Some(Source::BluRay));
    assert_eq!(r.video_codec, Some(V::Hevc));
    assert_eq!(r.audio, vec![A::Flac]);

    let r = parse("[Reaktor] Perfect Blue [1080p][x265][10-bit][Dual-Audio][5.1]");
    assert_eq!(r.title, "Perfect Blue");
    assert_eq!(r.group.as_deref(), Some("Reaktor"));
    assert_eq!(r.resolution, Some(1080));
    assert_eq!(r.video_codec, Some(V::Hevc));
    assert_eq!(r.bit_depth, Some(10));
    assert!(r.dual_audio);
    assert_eq!(r.episodes, None);

    let r = parse("FLCL S05.1080p HMAX WEB-DL DD2.0 H 264-VARYG");
    assert_eq!(r.title, "FLCL");
    assert_eq!(r.group.as_deref(), Some("VARYG"));
    assert_eq!(r.season, Some(5));
    assert_eq!(r.episodes, None);
    assert!(r.batch);
    assert_eq!(r.source, Some(Source::Web));
    assert_eq!(r.audio, vec![A::Dd]);
    assert_eq!(r.video_codec, Some(V::Avc));

    let r = parse("FLCL Grunge - 01 ~");
    assert_eq!(r.title, "FLCL Grunge");
    assert_eq!(r.episodes, Some(E::Single(1)));

    assert_eq!(parse("Chobits").title, "Chobits");
    assert_eq!(parse("Sonny Boy").title, "Sonny Boy");
}

#[test]
fn pack_suffixes_leave_the_title() {
    assert_eq!(parse("Chobits + Bonus Episodes").title, "Chobits");
    assert_eq!(parse("Some Show & Specials").title, "Some Show");
    assert_eq!(parse("Some Show with OVAs (2004)").title, "Some Show");
    assert_eq!(parse("Some Show + Movie [1080p]").title, "Some Show");
    // Only after a separator: the words alone are part of the title.
    assert_eq!(parse("Bonus Family").title, "Bonus Family");
    assert_eq!(parse("Movie Night & Friends").title, "Movie Night & Friends");
}

#[test]
fn fansub_episodes() {
    let r = parse("[SubsPlease] Sousou no Frieren - 05 (1080p) [ABCD1234].mkv");
    assert_eq!(r.title, "Sousou no Frieren");
    assert_eq!(r.group.as_deref(), Some("SubsPlease"));
    assert_eq!(r.episodes, Some(E::Single(5)));
    assert_eq!(r.resolution, Some(1080));
    assert_eq!(r.checksum.as_deref(), Some("ABCD1234"));
    assert!(!r.batch);

    let r = parse("[Group] Some Show - 03v2 [720p].mkv");
    assert_eq!((r.title.as_str(), r.episodes, r.version), ("Some Show", Some(E::Single(3)), Some(2)));

    let r = parse("[Erai-raws] Some Show - 01 ~ 12 [1080p][Multiple Subtitle]");
    assert_eq!(r.episodes, Some(E::Range(1, 12)));
    assert!(r.batch);

    let r = parse("[Group] Some Show 2nd Season - 03 [720p]");
    assert_eq!((r.title.as_str(), r.season, r.episodes), ("Some Show", Some(2), Some(E::Single(3))));

    let r = parse("[HorribleSubs] Some Show S2 - 07 [1080p].mkv");
    assert_eq!((r.title.as_str(), r.season, r.episodes), ("Some Show", Some(2), Some(E::Single(7))));

    let r = parse("[Group] Some Show 03 [720p]");
    assert_eq!((r.title.as_str(), r.episodes), ("Some Show", Some(E::Single(3))));

    let r = parse("[Judas] Some Show (Season 2) [1080p][HEVC x265 10bit][Dual-Audio][Eng-Subs] (Batch)");
    assert_eq!((r.title.as_str(), r.season), ("Some Show", Some(2)));
    assert!(r.batch && r.dual_audio);

    let r = parse("[Group] Some Show (01-26) [BD 1080p]");
    assert_eq!(r.episodes, Some(E::Range(1, 26)));
    assert_eq!(r.source, Some(Source::BluRay));
}

#[test]
fn scene_names() {
    let r = parse("Some.Movie.1997.1080p.BluRay.x264-GROUP.mkv");
    assert_eq!(r.title, "Some Movie");
    assert_eq!(r.year, Some(1997));
    assert_eq!(r.group.as_deref(), Some("GROUP"));
    assert_eq!(r.source, Some(Source::BluRay));
    assert_eq!(r.video_codec, Some(V::Avc));

    let r = parse("Runner.2049.2017.2160p.WEB-DL.DDP5.1.H.265-GRP");
    assert_eq!(r.title, "Runner 2049");
    assert_eq!(r.year, Some(2017));
    assert_eq!(r.resolution, Some(2160));
    assert_eq!(r.audio, vec![A::Ddp]);
    assert_eq!(r.video_codec, Some(V::Hevc));

    let r = parse("Some.Show.S01E03.1080p.WEB-DL.x264");
    assert_eq!((r.title.as_str(), r.season, r.episodes), ("Some Show", Some(1), Some(E::Single(3))));
    assert_eq!(r.group, None);

    let r = parse("Some Show S02E01-E03 720p HDTV");
    assert_eq!(r.episodes, Some(E::Range(1, 3)));
    assert_eq!(r.source, Some(Source::Tv));
}
