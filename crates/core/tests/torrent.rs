use std::time::Duration;

use sea_core::net;
use sea_core::torrent::{DownloadState, EngineConfig, EngineStatus, TorrentEngine};
use tokio_util::sync::CancellationToken;

fn cfg(tag: &str, interface: Option<&str>) -> EngineConfig {
    let root = std::env::temp_dir().join(format!("sea_torrent_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    EngineConfig {
        state_dir: root.join("state"),
        download_dir: root.join("dl"),
        interface: interface.map(str::to_string),
        download_kib: 0,
        upload_kib: 0,
        upnp: false,
    }
}

async fn wait_for(engine: &TorrentEngine, pred: impl Fn(&EngineStatus) -> bool) -> EngineStatus {
    for _ in 0..50 {
        let s = engine.status().await;
        if pred(&s) {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    engine.status().await
}

#[test]
fn lists_interfaces() {
    let all = net::list_interfaces();
    assert!(!all.is_empty(), "expected at least one network interface");
    assert!(net::interface_up(&all[0].name));
    assert!(!net::interface_up("sea-guy-no-such-iface"));
}

#[tokio::test]
async fn guard_blocks_when_interface_missing() {
    let token = CancellationToken::new();
    let engine = TorrentEngine::start(cfg("blocked", Some("sea-guy-no-such-iface")), token.clone());

    let status = wait_for(&engine, |s| matches!(s, EngineStatus::Blocked { .. })).await;
    assert!(matches!(status, EngineStatus::Blocked { .. }), "got {status:?}");

    let err = engine.add("magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c").await.unwrap_err();
    assert!(err.to_string().contains("blocked"), "{err}");

    token.cancel();
    engine.shutdown().await;
    assert_eq!(engine.status().await, EngineStatus::Stopped);
}

#[tokio::test]
async fn runs_without_interface_and_stops() {
    let token = CancellationToken::new();
    let engine = TorrentEngine::start(cfg("run", None), token.clone());
    let status = wait_for(&engine, |s| *s == EngineStatus::Running).await;
    assert_eq!(status, EngineStatus::Running);
    assert!(engine.list().await.is_empty());

    // Switching to a missing interface stops the session.
    let mut c = cfg("run2", Some("sea-guy-no-such-iface"));
    c.state_dir = std::env::temp_dir().join(format!("sea_torrent_run_{}", std::process::id())).join("state");
    engine.reconfigure(c).await;
    let status = wait_for(&engine, |s| matches!(s, EngineStatus::Blocked { .. })).await;
    assert!(matches!(status, EngineStatus::Blocked { .. }), "got {status:?}");

    token.cancel();
    engine.shutdown().await;
}

#[tokio::test]
async fn starts_fresh_when_session_list_is_unreadable() {
    let token = CancellationToken::new();
    let c = cfg("broken", None);
    // What a kill mid-write leaves behind.
    std::fs::create_dir_all(&c.state_dir).unwrap();
    std::fs::write(c.state_dir.join("session.json"), b"").unwrap();
    let state_dir = c.state_dir.clone();

    let engine = TorrentEngine::start(c, token.clone());
    let status = wait_for(&engine, |s| *s == EngineStatus::Running).await;
    assert_eq!(status, EngineStatus::Running);
    assert!(engine.take_reset().await, "the caller is told to re-add downloads");
    assert!(!engine.take_reset().await, "only once");
    let kept = std::fs::read_dir(&state_dir).unwrap().filter_map(|e| e.ok()).any(|e| {
        e.file_name().to_string_lossy().starts_with("session.json.broken-")
    });
    assert!(kept, "the broken file is kept aside, not deleted");

    token.cancel();
    engine.shutdown().await;
}

/// Downloads a few seconds of Big Buck Bunny (CC-BY, Blender Foundation).
/// `cargo test -p sea_core --test torrent -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_download() {
    const BBB: &str = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny\
        &tr=udp%3A%2F%2Fexplodie.org%3A6969&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce\
        &tr=wss%3A%2F%2Ftracker.btorrent.xyz&tr=wss%3A%2F%2Ftracker.openwebtorrent.com";
    let token = CancellationToken::new();
    let c = cfg("live", None);
    let dl_dir = c.download_dir.clone();
    let engine = TorrentEngine::start(c, token.clone());
    assert_eq!(wait_for(&engine, |s| *s == EngineStatus::Running).await, EngineStatus::Running);

    let added = tokio::time::timeout(Duration::from_secs(90), engine.add(BBB)).await.expect("metadata timeout").unwrap();
    eprintln!("added: {} ({} bytes)", added.name, added.total_bytes);
    // Multi-file torrent: librqbit's output folder is already <downloads>/<name>.
    assert_eq!(std::path::Path::new(&added.content_path), dl_dir.join(&added.name));
    assert_eq!(added.content_path, added.path);

    let mut best = 0;
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let d = engine.list().await.into_iter().next().unwrap();
        eprintln!("{:?} {:.1}% down {} B/s", d.state, d.progress * 100.0, d.down_speed);
        best = best.max(d.done_bytes);
        if best > 0 && d.state == DownloadState::Downloading {
            break;
        }
    }
    assert!(best > 0, "no bytes downloaded");

    engine.pause(&added.info_hash).await.unwrap();
    engine.remove(&added.info_hash, true).await.unwrap();
    token.cancel();
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(dl_dir.parent().unwrap());
}
