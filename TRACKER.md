# sea_guy: tracker

## Goal

A single-process media app (Rust core + Tauri 2 + Svelte 5): search torrent indexers, download with librqbit, import into a library and play in mpv, on Windows, Linux and Android. Next: share library state (list, watched, progress) between the user's devices through around, without syncing video files.

## Tasks

| ID | Task | Status | Done by |
| --- | --- | --- | --- |
| T0 | Project manager setup | done | manager |
| T1 | around as a dependency; Node started/stopped with Core; stable sync keys for media (AniList/IMDb/TMDB id) | todo | manager |
| T2 | Sync collections: watch later (+ saved magnets) and per-episode watched/position; merge rules | todo | manager |
| T3 | Settings → Devices: pair by 4-digit code, list/unpair/ban, sync status | todo | |
| T4 | Two-device test (two Cores on loopback) + docs | todo | |

## Decisions

| Date | Decision | Why |
| --- | --- | --- |
| 2026-11-13 | Sync via around: watch later, saved releases (magnets), watched, position. No video files, no downloads | User: share the list, not the videos |
| 2026-11-13 | Follows are not synced | User choice; auto-grab stays per device |
| 2026-11-13 | Merge: watched wins (OR), furthest position wins | User choice; no timestamps needed, both sides converge |
| 2026-11-13 | Pairing by 4-digit code only for now; QR later | Avoids an Android camera plugin |
| 2026-11-13 | Only titles with an AniList/IMDb/TMDB id sync | Local row ids differ per device; unmatched folders have no shared key |

## Log

- 2026-11-13: project set up with the project-manager workflow.
- 2026-11-13: T1 opened (around integration); open questions sent to the user.
- 2026-11-13: answers in; T1 split into T1–T4.
