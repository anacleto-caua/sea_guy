use sea_core::{paths::AppPaths, Core, Settings};

#[tokio::test]
async fn settings_roundtrip_and_shutdown() {
    let dir = std::env::temp_dir().join(format!("sea_core_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    // Portable data dirs (and tests) keep the library beside the data.
    let first = core.settings().await.unwrap();
    assert_eq!(first.library_dir, dir.join("media"));
    assert_eq!(first, Settings { library_dir: dir.join("media"), ..Default::default() });

    let s = Settings { audio_langs: vec!["eng".into()], bind_interface: Some("wg0".into()), ..Default::default() };
    core.save_settings(&s).await.unwrap();
    assert_eq!(core.settings().await.unwrap(), s);

    let token = core.shutdown_token();
    core.shutdown().await;
    assert!(token.is_cancelled());

    // Reopening sees the persisted settings.
    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    assert_eq!(core.settings().await.unwrap(), s);
    core.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
