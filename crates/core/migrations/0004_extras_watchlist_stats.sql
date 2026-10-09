-- Specials/extras live in season 0 with a human label ("Bonus - Recap 8.5").
ALTER TABLE episodes ADD COLUMN label TEXT;

-- Keyless movie/series metadata (Cinemeta, IMDb ids without the "tt").
ALTER TABLE media ADD COLUMN imdb_id INTEGER;
CREATE UNIQUE INDEX media_imdb ON media(imdb_id);

-- "Watch later": saved from Search, not downloaded yet.
ALTER TABLE media ADD COLUMN watchlist INTEGER NOT NULL DEFAULT 0;
CREATE TABLE saved_releases (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    media_id      INTEGER REFERENCES media(id) ON DELETE CASCADE,
    title         TEXT NOT NULL,
    link          TEXT NOT NULL UNIQUE,
    size_bytes    INTEGER,
    seeders       INTEGER,
    indexer_name  TEXT NOT NULL DEFAULT '',
    saved_at      TEXT NOT NULL DEFAULT (datetime('now'))
);

-- librqbit's counters reset every session; these accumulate across sessions.
ALTER TABLE downloads ADD COLUMN uploaded_total INTEGER NOT NULL DEFAULT 0;
ALTER TABLE downloads ADD COLUMN downloaded_total INTEGER NOT NULL DEFAULT 0;
ALTER TABLE downloads ADD COLUMN active_secs INTEGER NOT NULL DEFAULT 0;
