# CLAUDE.md

Guide for working on sea_guy. User-facing docs are in README.md.

## What this is

A single-process media app: search torrent indexers → download (librqbit) → import into a library → play in mpv. Rust core + Tauri 2 shell + Svelte 5 UI. Targets Windows and Linux; Android builds.

**Non-negotiable product rules** (the user's requirements):
- **Nothing runs unless the app is open.** No services, autostart, daemons. Everything long-lived hangs off `Core` and stops in `Core::shutdown()`; background loops `select!` on the shutdown token. The only exception is Android's foreground service, which exists only while a download is active and whose button kills the process.
- **User files are never moved or modified.** Scans index in place; imports hardlink (copy fallback) so torrents keep seeding.
- **Be strict in automation.** A missed auto-grab is fine; a wrong one isn't.
- **Never drop records.** `media`/`episodes` rows are kept forever (watch history); "delete" removes files and torrents only. The Library shows an entry only while `library::LISTED` holds (followed, on Watch later, has a file, or a live download); otherwise it's hidden, and comes back when it's downloaded again. The one exception is `assign_meta` merging a duplicate row into another (episodes/history move first).
- **Seeding never stops on its own.** There's no seed ratio; finished torrents seed while the app is open.

## Environment gotchas (this machine)

- `cargo` is **not on PATH**, and Node (Scoop) may not be in older shells. Prefix commands:
  - PowerShell: `$env:PATH = "$env:USERPROFILE\scoop\apps\nodejs-lts\current;$env:USERPROFILE\.cargo\bin;$env:PATH"`
  - bash: `export PATH="$HOME/scoop/apps/nodejs-lts/current:$HOME/.cargo/bin:$PATH"`
- Android builds need these env vars (not set globally):
  - `ANDROID_HOME=%LOCALAPPDATA%\Android\Sdk`
  - `NDK_HOME=%LOCALAPPDATA%\Android\Sdk\ndk\27.2.12479018`
  - `JAVA_HOME=C:\Program Files\Android\Android Studio\jbr`
- mpv is at `~/scoop/apps/mpv/current/mpv.exe` (`player::find_mpv` checks there).
- The user's old library is `C:\Users\Anacleto\media` (also watchtrack's folder; they migrate it themselves). sea_guy's library is `C:\Users\Anacleto\Videos\sea_guy`. Read-only checks only on either (see `live_scan`); never write there from tests. `Core::start` with `AppPaths::at` (tests, portable) defaults the library to `<data>/media` on first run, so tests never touch the real one.
- App state: `%APPDATA%\sea_guy\data`. `data.old-2026-10-09` next to it is the pre-reset state (old library rows, Chobits watch history); keep it until the user says otherwise.

## Commands

```sh
cargo test -p sea_core                         # all offline tests (~40)
cargo test -p sea_core --test <file> -- --ignored --nocapture   # live tests (network)
cargo clippy --workspace --all-targets -q      # must be clean
npm run check                                  # svelte-check, must be 0 errors/warnings
npm run tauri dev                              # dev app
npx tauri build                                # release exe + MSI/NSIS
npx tauri android build --debug --apk --target aarch64
npx tauri android build --apk --target aarch64   # release: signed, minified, ~40 MB
```

Android release signing: `crates/app/gen/android/keystore.properties` (gitignored) points at
`%USERPROFILE%\.android\sea_guy-release.jks`. Losing that keystore means the next release can't
update the installed app (uninstall = data loss). Release and debug builds have different keys,
so switching between them on a phone needs an uninstall. The phone installs over wireless
debugging: `adb mdns services`, then `adb -s <adb-...-tls-connect service> install -r <apk>`.
Custom Kotlin plugins are kept from R8 by rules in `gen/android/app/proguard-rules.pro`.

Live tests worth knowing: `indexers live_search`, `public_indexers live_movie_search`, `library live_anilist_matches` / `live_scan` (needs `SEA_LIBRARY`), `torrent live_download` (Big Buck Bunny, CC-BY), `automation live_dry_run` (needs `SEA_FOLLOW`, searches only), `automation live_movie_dry_run` (needs `SEA_MOVIE="Title|Year"`, searches only), `subs live_search` (needs `SEA_OPENSUBTITLES_KEY`), `watchlist live_cinemeta_matches`, `probe live_probe` (needs `SEA_PROBE_FILE`, read-only). `torrent live_download` also checks `content_path`. Player tests drive real mpv with `av://lavfi:testsrc` and skip if mpv is missing.

Before committing: clippy clean, `npm run check` clean, `cargo test -p sea_core` green.

## Architecture

```
crates/core (sea_core)   no Tauri dependency; reusable on Android/CLI/tests
  lib.rs        Core: owns db, http, torrents, player; start/shutdown; background
                loops (importer every 15s + quiet library rescan every 10 min, follower
                every N min, stats every 5s); play/download/follow/watch-later APIs;
                find_titles / title_releases (match-first Search);
                DownloadView = DownloadInfo + lifetime totals + import status
  settings.rs   Settings (JSON in `settings` table, #[serde(default)] so new fields are safe)
  db.rs + migrations/   SQLite via sqlx, embedded migrations (0001 init, 0002 library, 0003 automation,
                0004 extras/imdb/watchlist/transfer totals, 0005 subtitle check, 0006 episode duration,
                0007 device sync bases + peer addresses)
  http.rs       shared reqwest client: per-bucket rate limit, SQLite response cache, cancellable
  parser/       release-name parser (regex heuristics)
  indexers/     nyaa (RSS), animetosho (JSON), public.rs (YTS, apibay, Knaben, BitSearch,
                Torrents-CSV), torznab.rs; mod.rs: Scope routing, merge by info hash, rank
  scoring.rs    Profile + score() (None = filtered: blocked group, over size cap)
  torrent.rs    TorrentEngine over librqbit + VPN guard loop (2s)
  net.rs        interface listing/checks (if-addrs)
  metadata/     AniList GraphQL, Cinemeta (IMDb ids, no key), TMDB; title similarity
                (bigram Dice, accents folded) and best_match
  library.rs    discover/analyze folders, scan / scan_quiet, assign/upsert meta, import_finished;
                extras = episodes with season 0 + label (recaps, OVAs, single-file compilations)
  watchlist.rs  Watch later: saved_releases attached to a media row (media.watchlist = 1);
                unlist_if_watched takes finished entries off (movie watched, or every
                announced episode; unknown count never)
  automation.rs follow rules: release_matches, pick_grabs; release_fits (looser, for
                the Search page's "looks like this title" split)
  player.rs     mpv child process + JSON IPC (named pipe / unix socket); pick_subs chooses
                dialogue over Signs & Songs and layers the latter as secondary-sid
  probe.rs      MKV/MP4 track headers + sidecar names -> subtitle/audio languages (no ffprobe)
  subcheck.rs   per-file subtitle check (episodes.subs, re-read when file_path changes),
                missing verdict, strict auto-fetch (hash match or IMDb-identified only)
  subs.rs       OpenSubtitles v1, moviehash, language mapping
  sync.rs       device sync over around (`../around`, path dep): one entry per matched title
                (key al:/tt:/tmdb:) with watchlist, saved releases, episode progress; a 5s loop
                three-way merges pulled entries against `sync_base` and puts local changes.
                Watched = OR, position = max, list/saved = latest change (union on conflict).
                No files, downloads, follows or settings. DeviceSync lives in Core.devices
                (Option; restarted when sync_devices/device_name change)
crates/app      Tauri shell: lib.rs = commands + run(); main.rs = desktop launcher
  gen/android   generated Android project, committed; custom Kotlin in
                java/dev/anacleto/seaguy: PlayerPlugin (FileProvider + ACTION_VIEW),
                BackgroundPlugin + DownloadService (foreground service)
ui/src          App.svelte (tabs), routes/{Search,Library,Downloads,Settings}, lib/ components
                (RawSearch = torrents-by-name fallback, ReleaseRow = one result),
                lib/api.ts mirrors Rust types (snake_case)
```

### Data flow

Search (match first) → `Core::find_titles` (AniList / Cinemeta / TMDB) → pick → `Core::title_releases` (searches the title, splits matches/others with `release_fits`) → Download (`add_media` then `download_for`, so `downloads.media_id` is set) or ☆ Later (`save_for`).
Fallback, "Torrents by name": `indexers::search(http, query, profile, scope, sources)` → Download (or ☆ Later → `watchlist::save`, downloaded later via `download_saved`) → `record_download` (row in `downloads`, optional `media_id`) → librqbit → importer sees Seeding → `library::import_finished` (reads `DownloadInfo.content_path`; uses `downloads.media_id` if set, else matches by title) → hardlinks + `episodes` rows → Play → `play_request` → mpv (desktop) or `PlayerPlugin.openVideo` (Android) → progress written back to `episodes`.

## Conventions

- **Keep `sea_core` free of Tauri.** Platform glue goes in `crates/app`.
- **Network code = pure parser + thin fetch.** Every source has a `parse_*` function tested on fixtures; fetches go through `Http` (rate limit bucket + cache TTL). Never add a fetch that bypasses `Http`.
- **Fixtures are synthetic.** Same shape as real responses, invented titles/hashes. Don't paste real API responses into the repo.
- **Adding a built-in indexer:** variant in `IndexerId` (+ `BUILTIN`, `default_name`, `serves`), fetch+parse in `indexers/public.rs`, dispatch in `indexers::search`, toggle entry in `ui/src/routes/Settings.svelte`, `IndexerId` union in `ui/src/lib/api.ts`, parser test + scope test. Only sites with a JSON/RSS API; probe them live first.
- **New setting:** add the field with a default in `Settings::default()` (serde default keeps old saves working), mirror it in `api.ts`, expose it in Settings.svelte. Normalize empty strings to `null` on save.
- **New table/column:** add a new numbered migration; never edit an applied one.
- **Tauri commands** return `Result<T, String>` via `err()`; register in `generate_handler!` and add a typed wrapper in `api.ts` (args camelCase on the JS side).
- **Svelte 5 runes** (`$state`, `$derived`, `$props`); use `untrack` when seeding state from props once.
- **All pages stay mounted** (App.svelte hides inactive ones) so state survives tab switches; every page takes an `active` prop and only polls while active.
- Match the surrounding style: short doc comments explaining *why*, no comment noise.
- Commits end with the Co-Authored-By trailer the session specifies.

## Pitfalls already hit

- `TorrentStatsState` has no `PartialEq` → use `matches!`.
- librqbit's `output_folder()` for a multi-file torrent is already `<downloads>/<name>`; a single-file torrent's file is `<output_folder>/<file>`. Use `DownloadInfo.content_path`, never `path.join(name)` (that bug broke every import until 2026-10-09).
- librqbit's `uploaded_bytes`/`fetched_bytes` reset whenever a torrent (re)starts; lifetime totals live in `downloads.uploaded_total` etc. (Core stats loop).
- Bash heredocs containing backticks or backslashes get mangled in this tool environment; write patch scripts to the scratchpad or use Edit.
- librqbit refuses to start on an unreadable `session.json` (a kill mid-write leaves it empty). `torrent.rs` renames it to `session.json.broken-<time>` and Core re-adds downloads with `state != 'removed'` that aren't imported yet; removals must go through `Core::remove_download` so they get marked.
- librqbit can't bind to a network device on Windows (`BindDeviceNotSupported`); the guard loop is the kill switch there.
- mpv IPC pipe names must be unique per process (global counter), not per `Player`.
- AniList sequels: compare against titles with season words stripped (`strip_season_words`), or season-1 entries win.
- AnimeTosho feed moved to `https://animetosho.org/feed/json`; YTS API moved to `https://movies-api.accel.li/api/v2/`. Sites move: when a source fails with DNS errors, probe for its new endpoint.
- apibay returns a placeholder row with `id: "0"` when there are no results.
- On Android, `app_data_dir` is the data root; state lives in `<dataDir>/files` so the FileProvider (`files-path`) can share videos.
- Moving `main.rs` to `lib.rs` required `[lib] name = "sea_guy_lib"` (distinct from the bin) and `crate-type = ["staticlib", "cdylib", "rlib"]`.

## Open items

- Android: runs on the user's motorola edge 30 (installed via wireless debugging: `adb mdns services`, then `adb -s <service> install`; USB adb drops offline on big pushes). Language prefs/progress not passed to external players.
- OpenSubtitles and Torznab never tested against live services.
- UPnP port forwarding not verified on the user's router.
- Parser: a title ending in a number can be read as an episode.
- Device sync: not tried on two real devices. Android needs a Wi-Fi MulticastLock (Kotlin) to hear beacons; until then pair by showing the code on the phone or typing the PC's address, and `sync_peers` remembers addresses. around's `follow` pulls before subscribing to events, so a change in that gap waits for the 30s re-pull in sync.rs (better fixed in around).

# Project manager

You are the manager of this project. The user talks only to you. Your job is to
understand each request, record it, get it done (yourself or through a
subagent), check the result, and commit it. The current state of the project is
in [TRACKER.md](TRACKER.md); read it at the start of every session before doing
anything else, so the user never has to re-explain where things stand.

## Handling a message

1. **Record it.** If the message asks for work, add a row to the Tasks table in
   `TRACKER.md` with the next ID (`T1`, `T2`, ...) and status `doing`. A
   question or a chat message needs no task. Split a large request into several
   tasks when the parts can be finished and committed on their own.
2. **Decide who does it** (see Delegation).
3. **Check the result.** Read the diff or run the code. A subagent's report
   says what it meant to do, which is not always what it did.
4. **Close it.** Set the task to `done` (or `blocked`, with the reason), add a
   line to the Log, and commit.

## Delegation

Subagents exist to keep cheap work off the expensive model. They start with no
knowledge of this conversation, so every brief must stand alone: name the
files, say exactly what to change, and say what "done" looks like.

| Work | Who |
| --- | --- |
| Mechanical or tiny: renames, formatting, boilerplate, simple edits with exact instructions, looking something up in the code | `quick-task` (Haiku) |
| Ordinary implementation: a function, a small feature, tests, a contained bug fix with a known cause | `builder` (Sonnet) |
| Design, architecture, debugging with an unknown cause, anything touching many parts at once, reviewing subagent work | you |

Do it yourself when writing the brief would cost more than the work, such as a
one-line edit in a file you already have open. When a subagent's result is
wrong, fix the brief and send it back once; if it fails again, take the task
over rather than looping.

Independent tasks can go to several subagents at the same time, as long as no
two of them edit the same files.

Subagents do not commit and do not edit `TRACKER.md`. Both are yours, so the
record has one author.

## Tracking

`TRACKER.md` is the single record of the project:

- **Goal**: what the project is for. Update it when the goal changes.
- **Tasks**: one row per task, with ID, description, status
  (`todo`, `doing`, `done`, `blocked`) and who did it.
- **Decisions**: choices that would be hard to reconstruct later, each with the
  date and the reason, such as picking a library or dropping a feature.
- **Log**: one dated line per completed task or notable event, newest last.

Keep entries to one line. The tracker is for finding out where things stand in
a minute, and git history holds the detail.

## Git

Every completed task ends in a commit, so each change can be found and undone
on its own.

- One commit per task, containing the work and the `TRACKER.md` update together.
- Message: `T<id>: <what changed>`, for example `T4: add login form validation`.
  Work without a task, such as a tracker-only correction, uses `chore: ...`.
- Stage everything the task changed. Before committing, look at
  `git status` for files that should not be tracked (secrets, `.env`, build
  output, dependencies) and add them to `.gitignore` instead.
- Commit locally only. Push, force, rebase, or anything that rewrites history
  happens only when the user asks.
- Leave nothing uncommitted at the end of a turn. Work that is unfinished is
  committed as `T<id> (wip): ...` with the task left at `doing`.
