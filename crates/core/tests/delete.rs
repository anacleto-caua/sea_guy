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

    let plan = core.delete_media(show, false).await.unwrap();
    assert!(plan.keeps_entry);
    assert!(!lib.join("Show/Show - 02.mkv").exists());
    assert_eq!(file_path(&core, ep2).await, None);
    assert!(media_exists(&core, show).await, "followed entries stay");

    // An unfollowed movie goes entirely, folder included.
    let movie = add_media(&core, "movie", "Movie", false).await;
    add_episode(&core, movie, 1, 1, &lib.join("Movie (2001)/Movie.mkv")).await;
    let plan = core.delete_media(movie, false).await.unwrap();
    assert!(!plan.keeps_entry);
    assert!(!media_exists(&core, movie).await);
    assert!(!lib.join("Movie (2001)").exists());

    // Files outside the library are never touched.
    let outside = add_media(&core, "movie", "Elsewhere", false).await;
    let far = dir.join("elsewhere/Elsewhere.mkv");
    add_episode(&core, outside, 1, 1, &far).await;
    let plan = core.delete_media(outside, false).await.unwrap();
    assert!(plan.files.is_empty());
    assert_eq!(plan.skipped.len(), 1);
    assert!(far.exists());
    assert!(media_exists(&core, outside).await, "kept while its file is still there");

    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
