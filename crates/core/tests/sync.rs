//! Device sync: the merge rules, and two devices talking over loopback.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use sea_core::db;
use sea_core::sync::{self, DeviceSync, Progress, Saved, Title};
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

fn ep(w: bool, p: u32) -> Progress {
    Progress { w, p, d: None }
}

fn saved(links: &[&str]) -> BTreeMap<String, Saved> {
    links.iter().map(|l| (l.to_string(), Saved { title: format!("rel {l}"), ..Default::default() })).collect()
}

fn title(watchlist: bool, links: &[&str], eps: &[(&str, Progress)]) -> Title {
    Title {
        kind: "anime".into(),
        title: "Some Show".into(),
        watchlist,
        saved: saved(links),
        episodes: eps.iter().map(|(k, p)| (k.to_string(), *p)).collect(),
        ..Default::default()
    }
}

#[test]
fn watched_wins_and_furthest_position() {
    assert_eq!(Progress::combine(ep(true, 0), ep(false, 900)), ep(true, 0));
    assert_eq!(Progress::combine(ep(false, 300), ep(false, 900)), ep(false, 900));
    let local = title(true, &[], &[("1:1", ep(false, 100))]);
    let remote = title(true, &[], &[("1:1", ep(true, 0)), ("1:2", ep(false, 50))]);
    let m = sync::merge(Some(&local), &remote, Some(&local));
    assert_eq!(m.episodes["1:1"], ep(true, 0));
    assert_eq!(m.episodes["1:2"], ep(false, 50));
    // A watched episode isn't unwatched by an older view of it.
    let m = sync::merge(Some(&remote), &local, Some(&remote));
    assert_eq!(m.episodes["1:1"], ep(true, 0));
}

#[test]
fn list_changes_follow_the_side_that_made_them() {
    let base = title(true, &["a", "b"], &[]);
    // The other device took it off the list; nothing changed here.
    let m = sync::merge(Some(&base), &title(false, &[], &[]), Some(&base));
    assert!(!m.watchlist && m.saved.is_empty());
    // Here a release was removed and one added, there one was added.
    let local = title(true, &["a", "c"], &[]);
    let remote = title(true, &["a", "b", "d"], &[]);
    let m = sync::merge(Some(&local), &remote, Some(&base));
    assert_eq!(m.saved.keys().collect::<Vec<_>>(), ["a", "c", "d"]);
    // Taken off here, untouched there: stays off.
    let m = sync::merge(Some(&title(false, &[], &[])), &base, Some(&base));
    assert!(!m.watchlist && m.saved.is_empty());
    // No common base (first sync, or a conflict): the union.
    let m = sync::merge(Some(&title(false, &["a"], &[])), &title(true, &["b"], &[]), None);
    assert!(m.watchlist);
    assert_eq!(m.saved.len(), 2);
    // A title new here is taken as it is.
    assert_eq!(sync::merge(None, &base, None), base);
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sea_sync_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

async fn device(name: &str, token: &CancellationToken) -> (SqlitePool, DeviceSync) {
    let dir = temp_dir(name);
    let pool = db::open(&dir.join("sea_guy.db")).await.unwrap();
    let mut cfg = around::Config::new(dir.join("around"), name, sync::APP);
    cfg.port = 0;
    cfg.browser_port = None;
    cfg.discovery = None;
    let s = DeviceSync::start(pool.clone(), Arc::new(Mutex::new(())), cfg, token).await.unwrap();
    (pool, s)
}

fn lo(s: &DeviceSync) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], s.node().port()))
}

/// Polls `f` until it holds (sync runs on a 5 s tick plus pulled events).
async fn eventually(what: &str, mut f: impl AsyncFnMut() -> bool) {
    for _ in 0..100 {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn scalar(db: &SqlitePool, sql: &str) -> Option<i64> {
    sqlx::query_scalar(sql).fetch_optional(db).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn two_devices_share_the_list_and_progress() {
    let token = CancellationToken::new();
    let (pc_db, pc) = device("pc", &token).await;
    let (phone_db, phone) = device("phone", &token).await;

    // The phone types the PC's code; both then know where the other is.
    let code = pc.show_code().unwrap();
    assert_eq!(pc.view().code.as_deref(), Some(code.as_str()));
    assert_eq!(phone.join(&lo(&pc).to_string(), &code).await.unwrap(), "pc");
    pc.node().set_address(phone.node().id(), lo(&phone));
    pc.node().follow(phone.node().id());
    assert_eq!(pc.view().devices.len(), 1);
    eventually("both connected", async || pc.view().devices[0].online && phone.view().devices[0].online).await;

    // On the PC: a show on Watch later with a saved release, episode 1 watched,
    // episode 2 halfway, and its file. A title without metadata stays local.
    let show = sqlx::query("INSERT INTO media (kind, title, anilist_id, watchlist, total_episodes) VALUES ('anime', 'Some Show', 4242, 1, 12)")
        .execute(&pc_db)
        .await
        .unwrap()
        .last_insert_rowid();
    sqlx::query("INSERT INTO saved_releases (media_id, title, link) VALUES (?, '[Grp] Some Show - 03', 'magnet:?xt=urn:btih:aaaa')")
        .bind(show)
        .execute(&pc_db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO episodes (media_id, season, number, file_path, watched) VALUES (?, 1, 1, 'C:/x/01.mkv', 1)")
        .bind(show)
        .execute(&pc_db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO episodes (media_id, season, number, position_s, duration_s) VALUES (?, 1, 2, 610.7, 1420)")
        .bind(show)
        .execute(&pc_db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO media (kind, title, watchlist) VALUES ('anime', 'Unmatched Folder', 1)").execute(&pc_db).await.unwrap();
    pc.changed();

    eventually("the show on the phone", async || {
        scalar(&phone_db, "SELECT watchlist FROM media WHERE anilist_id = 4242").await == Some(1)
            && scalar(&phone_db, "SELECT COUNT(*) FROM saved_releases").await == Some(1)
            && scalar(&phone_db, "SELECT COUNT(*) FROM episodes WHERE watched = 1 AND number = 1").await == Some(1)
            && scalar(&phone_db, "SELECT CAST(position_s AS INTEGER) FROM episodes WHERE number = 2").await == Some(610)
    })
    .await;
    // Records only: no file paths cross over, and the unmatched title doesn't either.
    assert_eq!(scalar(&phone_db, "SELECT COUNT(*) FROM episodes WHERE file_path IS NOT NULL").await, Some(0));
    assert_eq!(scalar(&phone_db, "SELECT COUNT(*) FROM media").await, Some(1));

    // On the phone: episode 2 finished, and the saved release dropped.
    sqlx::query("UPDATE episodes SET watched = 1, position_s = 0 WHERE number = 2").execute(&phone_db).await.unwrap();
    sqlx::query("DELETE FROM saved_releases").execute(&phone_db).await.unwrap();
    phone.changed();
    eventually("the phone's changes on the PC", async || {
        scalar(&pc_db, "SELECT watched FROM episodes WHERE number = 2").await == Some(1)
            && scalar(&pc_db, "SELECT COUNT(*) FROM saved_releases").await == Some(0)
    })
    .await;
    // The PC's file is untouched by any of it.
    assert_eq!(scalar(&pc_db, "SELECT COUNT(*) FROM episodes WHERE file_path = 'C:/x/01.mkv'").await, Some(1));

    // Off the list on the PC: off on the phone too.
    sqlx::query("UPDATE media SET watchlist = 0 WHERE id = ?").bind(show).execute(&pc_db).await.unwrap();
    pc.changed();
    eventually("the removal on the phone", async || {
        scalar(&phone_db, "SELECT watchlist FROM media WHERE anilist_id = 4242").await == Some(0)
    })
    .await;

    pc.stop();
    phone.stop();
    token.cancel();
}
