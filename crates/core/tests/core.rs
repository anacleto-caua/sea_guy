use sea_core::{paths::AppPaths, Core, Settings};

#[tokio::test]
async fn settings_roundtrip_and_shutdown() {
    let dir = std::env::temp_dir().join(format!("sea_core_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let core = Core::start(AppPaths::at(&dir)).await.unwrap();
    assert_eq!(core.settings().await.unwrap(), Settings::default());

    let mut s = Settings::default();
    s.audio_langs = vec!["eng".into()];
    s.bind_interface = Some("wg0".into());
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
