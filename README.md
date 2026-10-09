# sea_guy

One desktop app (Windows, Linux; Android build available) that finds, downloads, organizes and plays anime, movies and TV. It replaces a Sonarr/Radarr/Prowlarr/qBittorrent/Jellyfin stack with a single process that runs **only while it's open**.

- **Kill switch by design:** no service, no autostart, no tray by default. Closing the window stops torrents, DHT, background checks and the mpv player. Nothing keeps running.
- **Files stay yours:** downloads and your library are plain files in a folder you choose (default `~/media`). Your existing folders are indexed where they are and never moved.

## Features

| Area | What it does |
|---|---|
| **Search** | Anime: nyaa (RSS) + AnimeTosho. Movies/TV: YTS, The Pirate Bay, Knaben (meta-search), BitSearch, Torrents-CSV. Plus any Torznab indexer (Jackett, Prowlarr, ...). Results from all sources are merged by info hash and ranked by your preferences. |
| **Release parsing** | Reads names like `[Group] Show - 05v2 (1080p) [ABCD1234].mkv` or `Show.S01E03.1080p.WEB-DL.x264-GRP`: title, season, episode(s), group, resolution, source, codecs, audio, dual-audio, batch. |
| **Downloads** | Built-in torrent engine (librqbit). Pause/resume/remove, speed limits, stop seeding at a ratio, resumes after restart. |
| **VPN kill switch** | Pick your VPN adapter in Settings: torrents won't start without it, and stop within 2 seconds if it drops. They restart when it's back. |
| **Library** | Scan existing folders, match them to AniList (anime, no key needed) or TMDB (movies/TV, free key). Posters, descriptions, episode lists, "Fix match" when a guess is wrong. |
| **Import** | Finished downloads are hardlinked into `Anime/<Title (Year)>/Season 01/<Title> - S01E03 [group].mkv` or `Movies/<Title (Year)>/`, subtitles and audio tracks included. The torrent keeps seeding from `Downloads/`; no extra disk space used. |
| **Playback** | mpv with your audio/subtitle language order (global or per show), external `.ass`/`.mka` files and `Fonts/` folders picked up automatically. Resume where you stopped; episodes are marked watched at the end or at 90%. |
| **Follow shows** | While the app is open, followed shows are checked every 30 minutes and new episodes download automatically. Strict matching: the wrong season or a spin-off isn't grabbed. Finished shows get one complete batch. |
| **Subtitles** | Per-episode search on OpenSubtitles (free API key) in your languages; exact-file matches first. Saved as `<video>.<lang>.srt` so mpv picks them up. |

## Install and run

**Windows, prebuilt (after a build, see below):**

- Standalone: `target\release\sea_guy.exe`. Copy it anywhere and run it.
- Installer: `target\release\bundle\nsis\sea_guy_0.1.0_x64-setup.exe` (or the `.msi` next to it).
- The exe isn't code-signed, so SmartScreen may warn the first time: **More info → Run anyway**.

**Requirements:** [mpv](https://mpv.io) for playback (`scoop install extras/mpv`), auto-detected from PATH or Scoop, or set its path in Settings. WebView2 is preinstalled on Windows 11.

**Portable mode:** put an empty file named `portable` next to the exe and all state lives in a `data/` folder beside it. Otherwise state is in `%APPDATA%\sea_guy` (Linux: `~/.local/share/sea_guy`).

## Using it

1. **Settings:** set your library folder, audio/subtitle languages (e.g. `jpn, eng` / `eng, por`), and optionally your VPN adapter, a TMDB key (movies) and an OpenSubtitles key.
2. **Library → Scan library:** indexes your existing folders and matches them. Fix any wrong match from the show page.
3. **Search:** choose Anime / Movies / TV / All, press **Download** on a result. It shows up in **Downloads** and is imported into the library when finished.
4. **Play:** open a show, press **Play / Resume**. Mark episodes watched, set per-show languages, or press **Subs** to fetch subtitles.
5. **Follow:** on a show page press **☆ Follow**, or **+ Add show** in the Library for something not on disk yet.

### Settings reference

| Setting | Notes |
|---|---|
| Library folder | Downloads go to `<library>/Downloads`, imports to `Anime/` and `Movies/`. |
| Audio / subtitle languages | ISO 639-2 codes in order of preference, passed to mpv. Each show can override them. |
| VPN kill switch | Adapter that must be up for torrents to run. Off = any network. |
| Speed limits, seed ratio | KiB/s (0 = unlimited); seeding pauses at the ratio. |
| Release preferences | Resolution, dual-audio, HEVC, preferred/blocked groups, minimum seeders. Separate movie profile with a size cap (15 GiB by default). |
| Follow interval | Minutes between new-episode checks (0 = off). Only while the app is open. |
| Sources | Turn built-in sources on/off. |
| Torznab indexers | URL + API key + categories, with a Test button. |
| TMDB / OpenSubtitles keys | Free; needed for movie metadata and for subtitles. |

## Building from source

Needs Rust (stable, MSVC on Windows), Node.js 20+ and, for Android, the Android SDK + NDK and a JDK 17+.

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
  src/metadata    AniList, TMDB, title matching
  src/player.rs   mpv + JSON IPC
  src/automation.rs  follow/auto-grab rules
  src/subs.rs     OpenSubtitles
  migrations/     SQLite schema
crates/app    Tauri shell: commands, Android plugins (gen/android)
ui/           Svelte 5 + TypeScript frontend
```

## Known limitations

- **Windows VPN kill switch is a watchdog**, not socket binding: librqbit can't bind to an adapter on Windows (it does on Linux). Turn on your VPN client's own kill switch as well.
- **Android:** playback is handed to an installed player (mpv-android recommended; VLC starts from the beginning). Language preferences and watch progress aren't carried over there. Background downloading uses a notification that only exists while something is downloading; its "Stop everything" button ends the app. Not yet tested on a physical device.
- **Not tested live:** OpenSubtitles (needs a key) and Torznab (needs Jackett/Prowlarr). Use the Test button / error messages.
- Release names whose title ends in a number (e.g. "Mob Psycho 100") can be misread as an episode number.
- Torrenting copyrighted material is illegal in many countries. Use a VPN and know your local laws.
