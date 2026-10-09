ALTER TABLE media ADD COLUMN last_checked TEXT;

-- Episodes auto-grabbed for a followed show, so they aren't grabbed twice
-- while the download is still running.
CREATE TABLE grabs (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    media_id     INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    episode      INTEGER NOT NULL,
    info_hash    TEXT,
    release_name TEXT NOT NULL,
    grabbed_at   TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (media_id, episode)
);
