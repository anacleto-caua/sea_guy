-- Device sync (sync.rs). What each synced title looked like after the last
-- sync, so a pulled change can be told apart from a local one (three-way merge).
CREATE TABLE sync_base (
    key   TEXT PRIMARY KEY NOT NULL,
    meta  TEXT NOT NULL
);

-- Last address each paired device was seen at, so one side that can't hear
-- beacons (Android without a multicast lock) can still reach the other.
CREATE TABLE sync_peers (
    id    TEXT PRIMARY KEY NOT NULL,
    addr  TEXT NOT NULL
);
