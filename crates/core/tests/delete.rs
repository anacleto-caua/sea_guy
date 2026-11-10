use std::path::Path;

use sea_core::{paths::AppPaths, Core};

async fn add_media(core: &Core, kind: &str, title: &str, followed: bool) -> i64 {
    sqlx::query_scalar("INSERT INTO media (kind, title, followed) VALUES (?, ?, ?) RETURNING id")
        .bind(kind)
        .bind(title)
        .bind(followed)
        .fetch_one(&core.db)
        .await
        .unwrap()
}

async fn add_episode(core: &Core, media_id: i64, season: i64, number: i64, path: &Path) -> i64 {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"video").unwrap();
    sqlx::query_scalar("INSERT INTO episodes (media_id, season, number, file_path) VALUES (?, ?, ?, ?) RETURNING id")
        .bind(media_id)
        .bind(season)
        .bind(number)
        .bind(path.to_string_lossy().as_ref())
        .fetch_one(&core.db)
        .await
        .unwrap()
}

async fn file_path(core: &Core, episode_id: i64) -> Option<String> {
    sqlx::query_scalar("SELECT file_path FROM episodes WHERE id = ?").bind(episode_id).fetch_one(&core.db).await.unwrap()
}

async fn media_exists(core: &Core, id: i64) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM media WHERE id = ?").bind(id).fetch_one(&core.db).await.unwrap() == 1
}

async fn listed(core: &Core, id: i64) -> bool {
    core.library().await.unwrap().iter().any(|m| m.id == id)
}

/// The DEBS / FLCL bug: an entry on Watch later whose files were deleted,
/// then taken off the list, stayed in the Library with no way to remove it.
#[tokio::test]
async fn delete_then_unlist_hides_the_entry() {
    let dir = std::env::temp_dir().join(format!("sea_core_unlist_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    let lib = core.settings().await.unwrap().library_dir;

    let movie = add_media(&core, "movie", "Some Film", false).await;
    add_episode(&core, movie, 1, 1, &lib.join("Movies/Some Film (2004)/Some Film (2004).mkv")).await;
    sqlx::query("INSERT INTO downloads (release_name, magnet, info_hash, state, media_id) VALUES ('x', 'magnet:?x', 'abc', 'removed', ?)")
        .bind(movie)
        .execute(&core.db)
        .await
        .unwrap();
    core.set_watch_later(movie, true).await.unwrap();

    let plan = core.delete_media(movie, false, None).await.unwrap();
    assert!(plan.watchlist && plan.listed, "still on Watch later");
    core.set_watch_later(movie, false).await.unwrap();
    assert!(!listed(&core, movie).await, "nothing left to show");
    assert!(media_exists(&core, movie).await, "but the record is kept");

    // Downloading it again brings the same entry back.
    sqlx::query("UPDATE downloads SET state = 'added', imported_at = NULL WHERE info_hash = 'abc'").execute(&core.db).await.unwrap();
    assert!(listed(&core, movie).await);

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Finishing a Watch later entry takes it off the list; a show only once
/// every announced episode is watched.
#[tokio::test]
async fn watched_entries_leave_watch_later() {
    let dir = std::env::temp_dir().join(format!("sea_core_watched_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    let lib = core.settings().await.unwrap().library_dir;
    let on_list = |id: i64| {
        let db = core.db.clone();
        async move { sqlx::query_scalar::<_, bool>("SELECT watchlist FROM media WHERE id = ?").bind(id).fetch_one(&db).await.unwrap() }
    };

    let movie = add_media(&core, "movie", "Film", false).await;
    let m = add_episode(&core, movie, 1, 1, &lib.join("Film/Film.mkv")).await;
    core.set_watch_later(movie, true).await.unwrap();
    core.set_watched(m, true).await.unwrap();
    assert!(!on_list(movie).await);
    assert!(listed(&core, movie).await, "the file is still there");

    let show = add_media(&core, "anime", "Show", false).await;
    sqlx::query("UPDATE media SET total_episodes = 2 WHERE id = ?").bind(show).execute(&core.db).await.unwrap();
    let e1 = add_episode(&core, show, 1, 1, &lib.join("Show/Show - 01.mkv")).await;
    let e2 = add_episode(&core, show, 1, 2, &lib.join("Show/Show - 02.mkv")).await;
    core.set_watch_later(show, true).await.unwrap();
    core.set_watched(e1, true).await.unwrap();
    assert!(on_list(show).await, "one of two watched");
    core.set_watched(e2, true).await.unwrap();
    assert!(!on_list(show).await);

    // Episode count unknown: never taken off automatically.
    let open = add_media(&core, "anime", "Airing", false).await;
    let a1 = add_episode(&core, open, 1, 1, &lib.join("Airing/Airing - 01.mkv")).await;
    core.set_watch_later(open, true).await.unwrap();
    core.set_watched(a1, true).await.unwrap();
    assert!(on_list(open).await);

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn delete_episodes_and_entries() {
    let dir = std::env::temp_dir().join(format!("sea_core_delete_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    let lib = core.settings().await.unwrap().library_dir;

    // A followed show: one episode, then the rest.
    let show = add_media(&core, "anime", "Show", true).await;
    let ep1 = add_episode(&core, show, 1, 1, &lib.join("Show/Show - 01.mkv")).await;
    let ep2 = add_episode(&core, show, 1, 2, &lib.join("Show/Show - 02.mkv")).await;
    std::fs::write(lib.join("Show/Show - 01.eng.srt"), b"subs").unwrap();
    std::fs::write(lib.join("Show/Show - 010.ass"), b"not ours").unwrap();

    let plan = core.delete_episode(ep1, true).await.unwrap();
    assert_eq!(plan.files.len(), 2, "video + its sidecar: {plan:?}");
    assert!(lib.join("Show/Show - 01.mkv").exists(), "dry run deletes nothing");

    core.delete_episode(ep1, false).await.unwrap();
    assert!(!lib.join("Show/Show - 01.mkv").exists());
    assert!(!lib.join("Show/Show - 01.eng.srt").exists());
    assert!(lib.join("Show/Show - 010.ass").exists(), "another stem's sidecar stays");
    assert_eq!(file_path(&core, ep1).await, None);
    let grabbed: Vec<i64> = sqlx::query_scalar("SELECT episode FROM grabs WHERE media_id = ?")
        .bind(show)
        .fetch_all(&core.db)
        .await
        .unwrap();
    assert_eq!(grabbed, vec![1], "the follower must not grab it again");

    let plan = core.delete_media(show, false, None).await.unwrap();
    assert!(plan.listed, "followed entries stay listed");
    assert!(!lib.join("Show/Show - 02.mkv").exists());
    assert_eq!(file_path(&core, ep2).await, None);
    assert!(media_exists(&core, show).await);

    // An unfollowed movie: files and folder go, the record (and its watch
    // history) stays, hidden from the Library.
    let movie = add_media(&core, "movie", "Movie", false).await;
    let m1 = add_episode(&core, movie, 1, 1, &lib.join("Movie (2001)/Movie.mkv")).await;
    core.set_watched(m1, true).await.unwrap();
    let plan = core.delete_media(movie, false, None).await.unwrap();
    assert!(!plan.listed);
    assert!(media_exists(&core, movie).await, "records are never dropped");
    assert!(!listed(&core, movie).await);
    assert!(!lib.join("Movie (2001)").exists());
    let watched: bool = sqlx::query_scalar("SELECT watched FROM episodes WHERE id = ?").bind(m1).fetch_one(&core.db).await.unwrap();
    assert!(watched, "watch history survives the delete");

    // Asked to keep it on Watch later: still listed, under that filter.
    let kept = add_media(&core, "movie", "Kept", false).await;
    add_episode(&core, kept, 1, 1, &lib.join("Kept (2002)/Kept.mkv")).await;
    let plan = core.delete_media(kept, false, Some(true)).await.unwrap();
    assert!(plan.listed && listed(&core, kept).await);

    // Files outside the library are never touched.
    let outside = add_media(&core, "movie", "Elsewhere", false).await;
    let far = dir.join("elsewhere/Elsewhere.mkv");
    add_episode(&core, outside, 1, 1, &far).await;
    let plan = core.delete_media(outside, false, None).await.unwrap();
    assert!(plan.files.is_empty());
    assert_eq!(plan.skipped.len(), 1);
    assert!(far.exists());
    assert!(plan.listed, "listed while its file is still there");

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
