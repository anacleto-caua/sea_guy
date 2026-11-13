# sea_guy

One desktop app (Windows, Linux; Android build available) that finds, downloads, organizes and plays anime, movies and TV. It replaces a Sonarr/Radarr/Prowlarr/qBittorrent/Jellyfin stack with a single process that runs **only while it's open**.

- **Kill switch by design:** no service, no autostart, no tray by default. Closing the window stops torrents, DHT, background checks and the mpv player. Nothing keeps running.
- **Files stay yours:** downloads and your library are plain files in a folder you choose (default `Videos/sea_guy`). Your existing folders are indexed where they are and never moved.

## Features

| Area | What it does |
|---|---|
| **Search** | Find the title first (AniList for anime, IMDb via Cinemeta or TMDB for movies/TV), then pick a release of it: results that look like that title (right season, right year) come first, the rest one click away. Downloads already know their show, so nothing is guessed on import. **Torrents by name** searches the sources directly, as before. Sources: anime from nyaa (RSS) + AnimeTosho. Movies/TV: YTS, The Pirate Bay, Knaben (meta-search), BitSearch, Torrents-CSV. Plus any Torznab indexer (Jackett, Prowlarr, ...). Results from all sources are merged by info hash and ranked by your preferences. Searches stay put when you switch tabs. |
| **Watch later** | **☆ Later** on a search result (or on the title itself) saves it to the Library without downloading. Download it from the show page whenever you want, or follow the show. Watching it to the end takes it off the list (a show once every announced episode is watched). Deleting an entry asks whether to keep it on Watch later. |
| **Release parsing** | Reads names like `[Group] Show - 05v2 (1080p) [ABCD1234].mkv` or `Show.S01E03.1080p.WEB-DL.x264-GRP`: title, season, episode(s), group, resolution, source, codecs, audio, dual-audio, batch. |
| **Downloads** | Built-in torrent engine (librqbit). Pause/resume/remove, **Stop all**, speed limits, resumes after restart. Finished torrents keep seeding while the app is open. Per torrent: total uploaded and ratio across sessions, active time, peers, import status (with retry). Engine uptime and session totals at the top. UPnP port forwarding so seeding works behind a router. |
| **VPN kill switch** | Pick your VPN adapter in Settings: torrents won't start without it, and stop within 2 seconds if it drops. They restart when it's back. |
| **Library** | Entries are never dropped from the database: deleting one removes its files and torrents but keeps its watch history, and it comes back as it was if you get it again. Opens on startup and refreshes itself: finished downloads and folders you drop in are picked up automatically (rescan every 10 min). Matched to AniList (anime) and IMDb via Cinemeta (movies/TV), both without keys, or TMDB if you add a key. Posters, descriptions, episode lists, specials/recaps/bonus files as "extras", "Fix match" when a guess is wrong. |
| **Import** | Finished downloads are hardlinked into `Anime/<Title (Year)>/Season 01/<Title> - S01E03 [group].mkv` or `Movies/<Title (Year)>/`, subtitles and audio tracks included. The torrent keeps seeding from `Downloads/`; no extra disk space used. |
| **Playback** | mpv with your audio/subtitle language order (global or per show), external `.ass`/`.mka` files and `Fonts/` folders picked up automatically. Resume where you stopped; episodes are marked watched at the end or at 90%. |
| **Follow shows** | While the app is open, followed shows are checked every 30 minutes and new episodes download automatically. Strict matching: the wrong season or a spin-off isn't grabbed. Finished shows get one complete batch. |
| **Devices** | Pair your PC and phone once with a 4-digit code (Settings → Devices); while sea_guy is open on both and they're on the same Wi-Fi, they share Watch later (with saved releases), what you've watched and where you stopped. Videos, downloads and followed shows stay on each device. Watched on any device wins; the furthest position wins. Built on [around](../around). |
| **Subtitles** | Per-episode search on OpenSubtitles (free API key) in your languages; exact-file matches first. Saved as `<video>.<lang>.srt` so mpv picks them up. |

## Install and run

**Windows, prebuilt (after a build, see below):**

- Standalone: `target\release\sea_guy.exe`. Copy it anywhere and run it.
- Installer: `target\release\bundle\nsis\sea_guy_0.1.0_x64-setup.exe` (or the `.msi` next to it).
- The exe isn't code-signed, so SmartScreen may warn the first time: **More info → Run anyway**.

**Requirements:** [mpv](https://mpv.io) for playback (`scoop install extras/mpv`), auto-detected from PATH or Scoop, or set its path in Settings. WebView2 is preinstalled on Windows 11.

**Portable mode:** put an empty file named `portable` next to the exe and all state lives in a `data/` folder beside it (library defaults to `data/media`). Otherwise state is in `%APPDATA%\sea_guy` (Linux: `~/.local/share/sea_guy`).

## Using it

1. **Settings:** set your library folder, audio/subtitle languages (e.g. `jpn, eng` / `eng, por`), and optionally your VPN adapter and an OpenSubtitles key. Use a folder of its own: don't point it at another tool's downloads.
2. **Library:** opens first. Folders already in the library directory are indexed automatically (or press **Scan library**). Fix any wrong match from the show page.
3. **Search:** All / Anime / Movies / TV, press **Download** on a result, or **☆ Later** to keep it for later. Downloads show up in **Downloads** and land in the library when finished.
4. **Play:** open a show, press **Play / Resume**. Mark episodes watched, set per-show languages, or press **Subs** to fetch subtitles.
5. **Follow:** on a show page press **☆ Follow**, or **+ Add show** in the Library for something not on disk yet.

### Settings reference

| Setting | Notes |
|---|---|
| Library folder | Downloads go to `<library>/Downloads`, imports to `Anime/`, `Movies/` and `TV/`. |
| Audio / subtitle languages | ISO 639-2 codes in order of preference, passed to mpv. Each show can override them. |
| VPN kill switch | Adapter that must be up for torrents to run. Off = any network. |
| Speed limits | KiB/s (0 = unlimited). |
| UPnP | Opens the torrent port on your router so peers can reach you; without it you rarely upload. Skipped when a VPN adapter is set. |
| Release preferences | Resolution, dual-audio, HEVC, preferred/blocked groups, minimum seeders. Separate movie profile with a size cap (15 GiB by default). |
| Follow interval | Minutes between new-episode checks (0 = off). Only while the app is open. |
| Sources | Turn built-in sources on/off. |
| Torznab indexers | URL + API key + categories, with a Test button. |
| Devices | Off by default. Sync with paired devices on the local network, and this device's name. Windows asks once to allow connections: allow private networks. |
| TMDB / OpenSubtitles keys | Free. TMDB is optional (movies/TV match via Cinemeta without it); OpenSubtitles is needed for the Subs button. |

## Building from source

Needs the [around](../around) repo checked out next to this one, Rust (stable, MSVC on Windows), Node.js 20+ and, for Android, the Android SDK + NDK and a JDK 17+.

```sh
npm install
npm run tauri dev        # run with hot reload (first compile takes a minute)
npx tauri build          # release exe + MSI + NSIS installer in target/release
cargo test -p sea_core   # tests (offline; live ones are #[ignore])
```

**Android** (debug APK for arm64 phones):

```sh
npx tauri android build --debug --apk --target aarch64
adb install crates/app/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

## Project layout

```
crates/core   sea_core: everything except UI (no Tauri dependency)
  src/parser      release-name parser
  src/indexers    nyaa, AnimeTosho, public JSON indexers, Torznab; merge + rank
  src/torrent.rs  librqbit engine + VPN guard
  src/library.rs  folder scan, matching, import
  src/metadata    AniList, Cinemeta (IMDb), TMDB, title matching
  src/watchlist.rs  Watch later
  src/player.rs   mpv + JSON IPC
  src/automation.rs  follow/auto-grab rules
  src/subs.rs     OpenSubtitles
  src/sync.rs     device sync (around): Watch later + watch progress
  migrations/     SQLite schema
crates/app    Tauri shell: commands, Android plugins (gen/android)
ui/           Svelte 5 + TypeScript frontend
```

## Known limitations

- **Windows VPN kill switch is a watchdog**, not socket binding: librqbit can't bind to an adapter on Windows (it does on Linux). Turn on your VPN client's own kill switch as well.
- **Android:** playback is handed to an installed player (mpv-android recommended; VLC starts from the beginning). Language preferences and watch progress aren't carried over there. Background downloading uses a notification that only exists while something is downloading; its "Stop everything" button ends the app. Not yet tested on a physical device.
- **Device sync** has only been tested with two devices on one machine. Titles sync only when matched to AniList, IMDb or TMDB, and only by the same id on both (an entry matched to AniList on one device and IMDb on the other syncs as two). Extras' watched flags stay local. Unmarking an episode is undone by a device that still has it watched. On Android, finding devices may need the PC to show the code (or typing the PC's address).
- **Not tested live:** OpenSubtitles (needs a key) and Torznab (needs Jackett/Prowlarr). Use the Test button / error messages.
- Release names whose title ends in a number (e.g. "Mob Psycho 100") can be misread as an episode number.
- Torrenting copyrighted material is illegal in many countries. Use a VPN and know your local laws.
