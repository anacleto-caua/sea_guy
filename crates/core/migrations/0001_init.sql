CREATE TABLE settings (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

-- A show or movie the user follows / has in the library.
CREATE TABLE media (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    kind        TEXT NOT NULL CHECK (kind IN ('anime', 'series', 'movie')),
    title       TEXT NOT NULL,
    year        INTEGER,
    anilist_id  INTEGER UNIQUE,
    tmdb_id     INTEGER UNIQUE,
    path        TEXT,
    -- per-show overrides; NULL = use global settings
    audio_langs TEXT,
    sub_langs   TEXT,
    followed    INTEGER NOT NULL DEFAULT 0,
    added_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE episodes (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    media_id    INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    season      INTEGER,
    number      INTEGER NOT NULL,
    file_path   TEXT,
    position_s  REAL NOT NULL DEFAULT 0,
    watched     INTEGER NOT NULL DEFAULT 0,
    UNIQUE (media_id, season, number)
);

CREATE TABLE downloads (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    media_id     INTEGER REFERENCES media(id) ON DELETE SET NULL,
    release_name TEXT NOT NULL,
    magnet       TEXT NOT NULL,
    info_hash    TEXT UNIQUE,
    state        TEXT NOT NULL DEFAULT 'queued',
    save_path    TEXT,
    added_at     TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Cached indexer/metadata responses so we don't hammer sources.
CREATE TABLE http_cache (
    url        TEXT PRIMARY KEY NOT NULL,
    body       TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);
