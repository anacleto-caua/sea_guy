# sea_guy: tracker

## Goal

A single-process media app (Rust core + Tauri 2 + Svelte 5): search torrent indexers, download with librqbit, import into a library and play in mpv, on Windows, Linux and Android. Next: share library state (list, watched, progress) between the user's devices through around, without syncing video files.

## Tasks

| ID | Task | Status | Done by |
| --- | --- | --- | --- |
| T0 | Project manager setup | done | manager |
| T1 | around as a dependency; Node started/stopped with Core; stable sync keys for media (AniList/IMDb/TMDB id) | done | manager |
| T2 | Sync collections: watch later (+ saved magnets) and per-episode watched/position; merge rules | done | manager |
| T3 | Settings → Devices: pair by 4-digit code, list/unpair/ban, sync status | done | manager |
| T4 | Two-device test (two devices on loopback) + docs | done | manager |
| T5 | Build the Android APK and install it on the user's phone | done | manager |
| T6 | Mobile layout: keep out of status/gesture bars, finger-sized controls | doing | manager |
| T7 | Release builds: desktop installers + signed Android APK, release on the phone | done | manager |

## Decisions

| Date | Decision | Why |
| --- | --- | --- |
| 2026-11-13 | Sync via around: watch later, saved releases (magnets), watched, position. No video files, no downloads | User: share the list, not the videos |
| 2026-11-13 | Follows are not synced | User choice; auto-grab stays per device |
| 2026-11-13 | Merge: watched wins (OR), furthest position wins | User choice; no timestamps needed, both sides converge |
| 2026-11-13 | Pairing by 4-digit code only for now; QR later | Avoids an Android camera plugin |
| 2026-11-13 | Sync off by default (Settings → Devices) | Starting a LAN server triggers the Windows firewall prompt; user opts in |
| 2026-11-13 | One entry per title; loop + `sync_base` three-way merge instead of hooking every write | Watch later/progress are written from many places; a 5s diff catches all of them |
| 2026-11-13 | Watch later and saved releases follow the latest change; union on conflict | Removals must sync, but a conflict never silently drops an entry |
| 2026-11-13 | Android insets handled natively (MainActivity pads the webview) | The system WebView reports env(safe-area-inset-*) as 0 under edge-to-edge |
| 2026-11-13 | Android release key in %USERPROFILE%\.android, never in the repo | Signing secret; same key needed for every future update |
| 2026-11-13 | Only titles with an AniList/IMDb/TMDB id sync | Local row ids differ per device; unmatched folders have no shared key |

## Log

- 2026-11-13: project set up with the project-manager workflow.
- 2026-11-13: T1 opened (around integration); open questions sent to the user.
- 2026-11-13: answers in; T1 split into T1–T4.
- 2026-11-13: T1–T4 done in one go: sync.rs + migration 0007, Settings → Devices, 7 Tauri commands, tests/sync.rs (merge rules + two devices on loopback). Found around's follow race (pull before subscribe); worked around with a 30s re-pull. Freed 7.7 GB of incremental cache (disk was full).
- 2026-11-13: T5: debug APK (arm64) built with device sync; waiting for the phone to be connected to install.
- 2026-11-13: T5 done: installed on the user's motorola edge 30 over wireless debugging (USB adb kept going offline); app starts, no crash in logcat. First run on a real device.
- 2026-11-13: T6: MainActivity insets + phone CSS (44px targets, 22px checkboxes, 2-up library grid, stacked release rows); APK installed, waiting for the user to check on the phone.
- 2026-11-13: T7 done: release MSI + NSIS setup + signed 41 MB APK (R8 keep rules for custom plugins); debug app uninstalled on the phone (user OK'd data loss), release installed and starts without errors.
