# CLAUDE.md

Guide for working on sea_guy. User-facing docs are in README.md.

## What this is

A single-process media app: search torrent indexers → download (librqbit) → import into a library → play in mpv. Rust core + Tauri 2 shell + Svelte 5 UI. Targets Windows and Linux; Android builds.

**Non-negotiable product rules** (the user's requirements):
- **Nothing runs unless the app is open.** No services, autostart, daemons. Everything long-lived hangs off `Core` and stops in `Core::shutdown()`; background loops `select!` on the shutdown token. The only exception is Android's foreground service, which exists only while a download is active and whose button kills the process.
- **User files are never moved or modified.** Scans index in place; imports hardlink (copy fallback) so torrents keep seeding.
- **Be strict in automation.** A missed auto-grab is fine; a wrong one isn't.

## Environment gotchas (this machine)

- `cargo` is **not on PATH**, and Node (Scoop) may not be in older shells. Prefix commands:
  - PowerShell: `$env:PATH = "$env:USERPROFILE\scoop\apps\nodejs-lts\current;$env:USERPROFILE\.cargo\bin;$env:PATH"`
  - bash: `export PATH="$HOME/scoop/apps/nodejs-lts/current:$HOME/.cargo/bin:$PATH"`
- Android builds need these env vars (not set globally):
  - `ANDROID_HOME=%LOCALAPPDATA%\Android\Sdk`
  - `NDK_HOME=%LOCALAPPDATA%\Android\Sdk\ndk\27.2.12479018`
  - `JAVA_HOME=C:\Program Files\Android\Android Studio\jbr`
- mpv is at `~/scoop/apps/mpv/current/mpv.exe` (`player::find_mpv` checks there).
- The user's real library is `C:\Users\Anacleto\media`. Read-only checks only (see `live_scan` test); never write there from tests.

## Commands

```sh
cargo test -p sea_core                         # all offline tests (~40)
cargo test -p sea_core --test <file> -- --ignored --nocapture   # live tests (network)
cargo clippy --workspace --all-targets -q      # must be clean
npm run check                                  # svelte-check, must be 0 errors/warnings
npm run tauri dev                              # dev app
npx tauri build                                # release exe + MSI/NSIS
npx tauri android build --debug --apk --target aarch64
```

Live tests worth knowing: `indexers live_search`, `public_indexers live_movie_search`, `library live_anilist_matches` / `live_scan` (needs `SEA_LIBRARY`), `torrent live_download` (Big Buck Bunny, CC-BY), `automation live_dry_run` (needs `SEA_FOLLOW`, searches only), `subs live_search` (needs `SEA_OPENSUBTITLES_KEY`). Player tests drive real mpv with `av://lavfi:testsrc` and skip if mpv is missing.

Before committing: clippy clean, `npm run check` clean, `cargo test -p sea_core` green.

## Architecture

```
crates/core (sea_core)   no Tauri dependency; reusable on Android/CLI/tests
  lib.rs        Core: owns db, http, torrents, player; start/shutdown; background
                loops (importer every 15s, follower every N min); play/download/follow APIs
  settings.rs   Settings (JSON in `settings` table, #[serde(default)] so new fields are safe)
  db.rs + migrations/   SQLite via sqlx, embedded migrations (0001 init, 0002 library, 0003 automation)
  http.rs       shared reqwest client: per-bucket rate limit, SQLite response cache, cancellable
  parser/       release-name parser (regex heuristics)
  indexers/     nyaa (RSS), animetosho (JSON), public.rs (YTS, apibay, Knaben, BitSearch,
                Torrents-CSV), torznab.rs; mod.rs: Scope routing, merge by info hash, rank
  scoring.rs    Profile + score() (None = filtered: blocked group, over size cap)
  torrent.rs    TorrentEngine over librqbit + VPN guard loop (2s)
  net.rs        interface listing/checks (if-addrs)
  metadata/     AniList GraphQL, TMDB; title similarity (bigram Dice) and best_match
  library.rs    discover/analyze folders, scan, assign/upsert meta, import_finished
  automation.rs follow rules: release_matches, pick_grabs
  player.rs     mpv child process + JSON IPC (named pipe / unix socket)
  subs.rs       OpenSubtitles v1, moviehash, language mapping
crates/app      Tauri shell: lib.rs = commands + run(); main.rs = desktop launcher
  gen/android   generated Android project, committed; custom Kotlin in
                java/dev/anacleto/seaguy: PlayerPlugin (FileProvider + ACTION_VIEW),
                BackgroundPlugin + DownloadService (foreground service)
ui/src          App.svelte (tabs), routes/{Search,Library,Downloads,Settings}, lib/ components,
                lib/api.ts mirrors Rust types (snake_case)
```

### Data flow

Search → `indexers::search(http, query, profile, scope, sources)` → Download → `record_download` (row in `downloads`, optional `media_id`) → librqbit → importer sees Seeding → `library::import_finished` (uses `downloads.media_id` if set, else matches by title) → hardlinks + `episodes` rows → Play → `play_request` → mpv (desktop) or `PlayerPlugin.openVideo` (Android) → progress written back to `episodes`.

## Conventions

- **Keep `sea_core` free of Tauri.** Platform glue goes in `crates/app`.
- **Network code = pure parser + thin fetch.** Every source has a `parse_*` function tested on fixtures; fetches go through `Http` (rate limit bucket + cache TTL). Never add a fetch that bypasses `Http`.
- **Fixtures are synthetic.** Same shape as real responses, invented titles/hashes. Don't paste real API responses into the repo.
- **Adding a built-in indexer:** variant in `IndexerId` (+ `BUILTIN`, `default_name`, `serves`), fetch+parse in `indexers/public.rs`, dispatch in `indexers::search`, toggle entry in `ui/src/routes/Settings.svelte`, `IndexerId` union in `ui/src/lib/api.ts`, parser test + scope test. Only sites with a JSON/RSS API; probe them live first.
- **New setting:** add the field with a default in `Settings::default()` (serde default keeps old saves working), mirror it in `api.ts`, expose it in Settings.svelte. Normalize empty strings to `null` on save.
- **New table/column:** add a new numbered migration; never edit an applied one.
- **Tauri commands** return `Result<T, String>` via `err()`; register in `generate_handler!` and add a typed wrapper in `api.ts` (args camelCase on the JS side).
- **Svelte 5 runes** (`$state`, `$derived`, `$props`); use `untrack` when seeding state from props once.
- Match the surrounding style: short doc comments explaining *why*, no comment noise.
- Commits end with the Co-Authored-By trailer the session specifies.

## Pitfalls already hit

- `TorrentStatsState` has no `PartialEq` → use `matches!`.
- librqbit can't bind to a network device on Windows (`BindDeviceNotSupported`); the guard loop is the kill switch there.
- mpv IPC pipe names must be unique per process (global counter), not per `Player`.
- AniList sequels: compare against titles with season words stripped (`strip_season_words`), or season-1 entries win.
- AnimeTosho feed moved to `https://animetosho.org/feed/json`; YTS API moved to `https://movies-api.accel.li/api/v2/`. Sites move: when a source fails with DNS errors, probe for its new endpoint.
- apibay returns a placeholder row with `id: "0"` when there are no results.
- On Android, `app_data_dir` is the data root; state lives in `<dataDir>/files` so the FileProvider (`files-path`) can share videos.
- Moving `main.rs` to `lib.rs` required `[lib] name = "sea_guy_lib"` (distinct from the bin) and `crate-type = ["staticlib", "cdylib", "rlib"]`.

## Open items

- Android: not run on a real device yet; language prefs/progress not passed to external players.
- OpenSubtitles and Torznab never tested against live services.
- Parser: a title ending in a number can be read as an episode.
