
use sea_core::automation::{FollowReport, LaterReport};
use sea_core::indexers::{Scope, SearchResponse, TorznabIndexer};
use sea_core::library::{ImportResult, MediaDetail, MediaSummary, ScanReport};
use sea_core::metadata::{MediaKind, MediaMeta, MetaSource};
use sea_core::player::{find_mpv, NowPlaying};
use sea_core::subs::SubtitleHit;
use sea_core::sync::DevicesView;
use sea_core::torrent::{DownloadInfo, EngineStatus, SessionInfo};
use sea_core::watchlist::SaveRequest;
use sea_core::{net, parser, paths::AppPaths, Core, DeletePlan, DownloadView, Settings, TitleHit, TitleReleases};
use serde::Serialize;
use tauri::{Manager, RunEvent, State};

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    data_dir: String,
    portable: bool,
}

#[tauri::command]
fn app_info(core: State<'_, Core>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        data_dir: core.paths.data_dir.display().to_string(),
        portable: core.paths.portable,
    }
}

#[tauri::command]
async fn get_settings(core: State<'_, Core>) -> CmdResult<Settings> {
    core.settings().await.map_err(err)
}

#[tauri::command]
async fn save_settings(core: State<'_, Core>, settings: Settings) -> CmdResult<()> {
    core.save_settings(&settings).await.map_err(err)
}

#[tauri::command]
fn parse_release(name: String) -> parser::Release {
    parser::parse(&name)
}

#[tauri::command]
async fn search(core: State<'_, Core>, query: String, scope: Option<Scope>) -> CmdResult<SearchResponse> {
    core.search(&query, scope.unwrap_or_default()).await.map_err(err)
}

#[tauri::command]
async fn test_torznab(core: State<'_, Core>, indexer: TorznabIndexer) -> CmdResult<()> {
    core.test_torznab(&indexer).await.map_err(err)
}

#[tauri::command]
async fn download(core: State<'_, Core>, release_name: String, magnet: String) -> CmdResult<DownloadInfo> {
    core.download(&release_name, &magnet).await.map_err(err)
}

#[tauri::command]
async fn list_downloads(core: State<'_, Core>) -> CmdResult<Vec<DownloadView>> {
    core.downloads().await.map_err(err)
}

#[tauri::command]
async fn session_info(core: State<'_, Core>) -> CmdResult<Option<SessionInfo>> {
    Ok(core.torrents.session_info().await)
}

#[tauri::command]
async fn pause_all(core: State<'_, Core>) -> CmdResult<usize> {
    core.torrents.pause_all().await.map_err(err)
}

#[tauri::command]
async fn resume_all(core: State<'_, Core>) -> CmdResult<usize> {
    core.torrents.resume_all().await.map_err(err)
}

#[tauri::command]
async fn retry_import(core: State<'_, Core>, info_hash: String) -> CmdResult<()> {
    core.retry_import(&info_hash).await.map_err(err)
}

#[tauri::command]
async fn save_for_later(core: State<'_, Core>, release: SaveRequest, scope: Option<Scope>) -> CmdResult<i64> {
    core.save_for_later(&release, scope.unwrap_or_default()).await.map_err(err)
}

/// Search step 1: titles matching the query, from metadata.
#[tauri::command]
async fn find_titles(core: State<'_, Core>, query: String, scope: Option<Scope>) -> CmdResult<Vec<TitleHit>> {
    core.find_titles(&query, scope.unwrap_or_default()).await.map_err(err)
}

/// Search step 2: torrents for a picked title.
#[tauri::command]
async fn title_releases(core: State<'_, Core>, meta: MediaMeta) -> CmdResult<TitleReleases> {
    core.title_releases(&meta).await.map_err(err)
}

#[tauri::command]
async fn save_for(core: State<'_, Core>, media_id: i64, release: SaveRequest) -> CmdResult<()> {
    core.save_for(media_id, &release).await.map_err(err)
}

#[tauri::command]
async fn move_to_later(core: State<'_, Core>, info_hash: String) -> CmdResult<i64> {
    core.move_to_later(&info_hash).await.map_err(err)
}

#[tauri::command]
async fn download_saved(core: State<'_, Core>, saved_id: i64) -> CmdResult<DownloadInfo> {
    core.download_saved(saved_id).await.map_err(err)
}

#[tauri::command]
async fn grab_for_later(core: State<'_, Core>, media_id: i64) -> CmdResult<LaterReport> {
    core.grab_for_later(media_id).await.map_err(err)
}

#[tauri::command]
async fn download_for(core: State<'_, Core>, media_id: i64, release_name: String, link: String) -> CmdResult<DownloadInfo> {
    core.download_for(media_id, &release_name, &link).await.map_err(err)
}

#[tauri::command]
async fn remove_saved(core: State<'_, Core>, saved_id: i64) -> CmdResult<()> {
    core.remove_saved(saved_id).await.map_err(err)
}

#[tauri::command]
async fn set_watch_later(core: State<'_, Core>, media_id: i64, on: bool) -> CmdResult<()> {
    core.set_watch_later(media_id, on).await.map_err(err)
}

#[tauri::command]
async fn engine_status(core: State<'_, Core>) -> CmdResult<EngineStatus> {
    Ok(core.torrents.status().await)
}

#[tauri::command]
async fn pause_download(core: State<'_, Core>, info_hash: String) -> CmdResult<()> {
    core.torrents.pause(&info_hash).await.map_err(err)
}

#[tauri::command]
async fn resume_download(core: State<'_, Core>, info_hash: String) -> CmdResult<()> {
    core.torrents.resume(&info_hash).await.map_err(err)
}

#[tauri::command]
async fn remove_download(core: State<'_, Core>, info_hash: String, delete_files: bool) -> CmdResult<()> {
    core.remove_download(&info_hash, delete_files).await.map_err(err)
}

/// Delete a library entry's files and torrents; `dry_run` only reports.
/// `later` puts the entry on / takes it off Watch later in the same go.
#[tauri::command]
async fn delete_media(core: State<'_, Core>, media_id: i64, dry_run: bool, later: Option<bool>) -> CmdResult<DeletePlan> {
    core.delete_media(media_id, dry_run, later).await.map_err(err)
}

#[tauri::command]
async fn delete_episode(core: State<'_, Core>, episode_id: i64, dry_run: bool) -> CmdResult<DeletePlan> {
    core.delete_episode(episode_id, dry_run).await.map_err(err)
}

#[tauri::command]
async fn scan_library(core: State<'_, Core>) -> CmdResult<ScanReport> {
    core.scan_library().await.map_err(err)
}

#[tauri::command]
async fn import_now(core: State<'_, Core>) -> CmdResult<Vec<ImportResult>> {
    core.import_now().await.map_err(err)
}

#[tauri::command]
async fn library_list(core: State<'_, Core>) -> CmdResult<Vec<MediaSummary>> {
    core.library().await.map_err(err)
}

#[tauri::command]
async fn library_get(core: State<'_, Core>, id: i64) -> CmdResult<MediaDetail> {
    core.media(id).await.map_err(err)
}

#[tauri::command]
async fn metadata_search(
    core: State<'_, Core>,
    source: MetaSource,
    kind: MediaKind,
    query: String,
) -> CmdResult<Vec<MediaMeta>> {
    core.metadata_search(source, kind, &query).await.map_err(err)
}

#[tauri::command]
async fn set_match(
    core: State<'_, Core>,
    media_id: i64,
    source: MetaSource,
    kind: MediaKind,
    id: i64,
) -> CmdResult<MediaDetail> {
    core.set_match(media_id, source, kind, id).await.map_err(err)
}

#[tauri::command]
async fn play_episode(app: tauri::AppHandle, core: State<'_, Core>, episode_id: i64) -> CmdResult<()> {
    start_playback(&app, &core, episode_id).await
}

/// Play the first unwatched episode; errors if everything is watched.
#[tauri::command]
async fn play_next(app: tauri::AppHandle, core: State<'_, Core>, media_id: i64) -> CmdResult<()> {
    let ep = core.next_episode(media_id).await.map_err(err)?.ok_or("nothing left to watch")?;
    start_playback(&app, &core, ep).await
}

/// Desktop: our own mpv with progress tracking. Android: hand the file to an
/// installed player (mpv-android, VLC...); progress there isn't reported back.
async fn start_playback(app: &tauri::AppHandle, core: &Core, episode_id: i64) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let (req, _) = core.play_request(episode_id, Vec::new()).await.map_err(err)?;
        let args = android::OpenVideo {
            path: req.target,
            title: Some(req.title),
            position_ms: (req.start_s * 1000.0) as i64,
        };
        app.state::<android::Player>()
            .0
            .run_mobile_plugin::<serde_json::Value>("openVideo", args)
            .map(|_| ())
            .map_err(err)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        core.play_episode(episode_id).await.map_err(err)
    }
}

#[cfg(target_os = "android")]
mod android {
    use serde::Serialize;
    use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
    use tauri::Manager;

    /// Handle to `PlayerPlugin.kt` in the generated Android project.
    pub struct Player(pub PluginHandle<tauri::Wry>);
    /// Handle to `BackgroundPlugin.kt` (starts/stops `DownloadService`).
    pub struct Background(pub PluginHandle<tauri::Wry>);

    #[derive(Serialize)]
    struct SetActive {
        active: bool,
        text: String,
    }

    /// Run the foreground service only while something is downloading.
    pub fn watch_downloads(app: tauri::AppHandle) {
        tauri::async_runtime::spawn(async move {
            let core = app.state::<sea_core::Core>();
            let token = core.shutdown_token();
            let mut last: Option<usize> = None;
            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
                }
                let active = core
                    .torrents
                    .list()
                    .await
                    .iter()
                    .filter(|d| {
                        matches!(d.state, sea_core::torrent::DownloadState::Downloading | sea_core::torrent::DownloadState::Initializing)
                    })
                    .count();
                if last == Some(active) {
                    continue;
                }
                last = Some(active);
                let text = match active {
                    0 => String::new(),
                    1 => "1 download in progress".into(),
                    n => format!("{n} downloads in progress"),
                };
                let args = SetActive { active: active > 0, text };
                if let Err(e) = app.state::<Background>().0.run_mobile_plugin::<serde_json::Value>("setActive", args) {
                    tracing::warn!("download service: {e}");
                }
            }
        });
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OpenVideo {
        pub path: String,
        pub title: Option<String>,
        pub position_ms: i64,
    }

    pub fn init() -> TauriPlugin<tauri::Wry> {
        Builder::new("seaplayer")
            .setup(|app, api| {
                app.manage(Player(api.register_android_plugin("dev.anacleto.seaguy", "PlayerPlugin")?));
                app.manage(Background(api.register_android_plugin("dev.anacleto.seaguy", "BackgroundPlugin")?));
                Ok(())
            })
            .build()
    }
}

#[tauri::command]
async fn stop_playback(core: State<'_, Core>) -> CmdResult<()> {
    core.player.stop().await;
    Ok(())
}

#[tauri::command]
async fn now_playing(core: State<'_, Core>) -> CmdResult<Option<NowPlaying>> {
    Ok(core.player.now_playing().await)
}

#[tauri::command]
async fn set_watched(core: State<'_, Core>, episode_id: i64, watched: bool) -> CmdResult<()> {
    core.set_watched(episode_id, watched).await.map_err(err)
}

#[tauri::command]
async fn set_media_langs(
    core: State<'_, Core>,
    media_id: i64,
    audio: Option<String>,
    subs: Option<String>,
) -> CmdResult<()> {
    core.set_media_langs(media_id, audio, subs).await.map_err(err)
}

#[tauri::command]
async fn set_followed(core: State<'_, Core>, media_id: i64, followed: bool) -> CmdResult<()> {
    core.set_followed(media_id, followed).await.map_err(err)
}

#[tauri::command]
async fn add_media(core: State<'_, Core>, source: MetaSource, kind: MediaKind, id: i64, follow: bool) -> CmdResult<i64> {
    core.add_media(source, kind, id, follow).await.map_err(err)
}

#[tauri::command]
async fn check_followed(core: State<'_, Core>) -> CmdResult<Vec<FollowReport>> {
    core.check_followed().await.map_err(err)
}

#[tauri::command]
async fn find_subtitles(core: State<'_, Core>, episode_id: i64) -> CmdResult<Vec<SubtitleHit>> {
    core.find_subtitles(episode_id).await.map_err(err)
}

/// Fetch subtitles now for a show's files that have none in the preferred languages.
#[tauri::command]
async fn fetch_missing_subtitles(core: State<'_, Core>, media_id: i64) -> CmdResult<sea_core::subcheck::FetchReport> {
    core.fetch_missing_subtitles(media_id).await.map_err(err)
}

#[tauri::command]
async fn download_subtitle(core: State<'_, Core>, episode_id: i64, file_id: i64, language: String) -> CmdResult<String> {
    core.download_subtitle(episode_id, file_id, &language).await.map_err(err)
}

/// Which mpv would be used, for the Settings page.
#[tauri::command]
async fn mpv_location(core: State<'_, Core>) -> CmdResult<Option<String>> {
    if cfg!(target_os = "android") {
        return Ok(Some("your installed video player app (mpv-android recommended)".into()));
    }
    let s = core.settings().await.map_err(err)?;
    Ok(find_mpv(s.mpv_path.as_deref()).map(|p| p.display().to_string()))
}

#[tauri::command]
async fn devices(core: State<'_, Core>) -> CmdResult<DevicesView> {
    Ok(core.devices().await)
}

#[tauri::command]
async fn pair_show_code(core: State<'_, Core>) -> CmdResult<String> {
    core.pair_show_code().await.map_err(err)
}

#[tauri::command]
async fn pair_cancel(core: State<'_, Core>) -> CmdResult<()> {
    core.pair_cancel().await.map_err(err)
}

/// `host`: a device id from the nearby list, or an address typed by hand.
#[tauri::command]
async fn pair_join(core: State<'_, Core>, host: String, code: String) -> CmdResult<String> {
    core.pair_join(&host, &code).await.map_err(err)
}

#[tauri::command]
async fn forget_device(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.forget_device(&id).await.map_err(err)
}

#[tauri::command]
async fn ban_device(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.ban_device(&id).await.map_err(err)
}

#[tauri::command]
async fn sync_devices_now(core: State<'_, Core>) -> CmdResult<usize> {
    core.sync_devices_now().await.map_err(err)
}

#[tauri::command]
fn list_interfaces() -> Vec<net::Interface> {
    net::list_interfaces()
}

/// Reveal a folder in the OS file manager.
#[tauri::command]
fn open_path(path: String) -> CmdResult<()> {
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program).arg(&path).spawn().map(|_| ()).map_err(err)
}

/// Where sea_guy keeps its state: portable/OS data dir on desktop, the app's
/// private data dir on mobile (there's no exe folder or home dir there).
#[cfg(desktop)]
fn app_paths(_app: &tauri::App) -> tauri::Result<AppPaths> {
    Ok(AppPaths::detect())
}

/// `<dataDir>/files` is Android's filesDir: the one place our FileProvider can
/// share, so the library lives there and videos can be opened by other apps.
#[cfg(mobile)]
fn app_paths(app: &tauri::App) -> tauri::Result<AppPaths> {
    use tauri::Manager as _;
    Ok(AppPaths::at(app.path().app_data_dir()?.join("files")))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android::init());
    let app = builder
        .setup(|app| {
            let core = tauri::async_runtime::block_on(Core::start(app_paths(app)?))?;
            app.manage(core);
            #[cfg(target_os = "android")]
            android::watch_downloads(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_settings,
            save_settings,
            parse_release,
            search,
            download,
            list_downloads,
            engine_status,
            pause_download,
            resume_download,
            remove_download,
            delete_media,
            delete_episode,
            list_interfaces,
            open_path,
            scan_library,
            import_now,
            library_list,
            library_get,
            metadata_search,
            set_match,
            play_episode,
            play_next,
            stop_playback,
            now_playing,
            set_watched,
            set_media_langs,
            mpv_location,
            set_followed,
            add_media,
            check_followed,
            test_torznab,
            find_subtitles,
            download_subtitle,
            fetch_missing_subtitles,
            session_info,
            pause_all,
            resume_all,
            retry_import,
            save_for_later,
            find_titles,
            title_releases,
            save_for,
            move_to_later,
            download_saved,
            grab_for_later,
            download_for,
            remove_saved,
            set_watch_later,
            devices,
            pair_show_code,
            pair_cancel,
            pair_join,
            forget_device,
            ban_device,
            sync_devices_now,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build sea_guy");

    // Kill switch: closing the last window exits the process, and on exit
    // every background task is cancelled before the runtime goes away.
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(core) = handle.try_state::<Core>() {
                tauri::async_runtime::block_on(core.shutdown());
            }
        }
    });
}
