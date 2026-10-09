ALTER TABLE media ADD COLUMN cover_url TEXT;
ALTER TABLE media ADD COLUMN banner_url TEXT;
ALTER TABLE media ADD COLUMN description TEXT;
-- AniList format (TV, MOVIE, OVA, ONA, SPECIAL, TV_SHORT) or TMDB movie/tv
ALTER TABLE media ADD COLUMN format TEXT;
ALTER TABLE media ADD COLUMN status TEXT;
ALTER TABLE media ADD COLUMN total_episodes INTEGER;
-- JSON array of other titles (english, native, synonyms), for matching
ALTER TABLE media ADD COLUMN alt_titles TEXT NOT NULL DEFAULT '[]';
-- 1 = user picked the match; rescans never override it
ALTER TABLE media ADD COLUMN manual_match INTEGER NOT NULL DEFAULT 0;

ALTER TABLE downloads ADD COLUMN imported_at TEXT;
ALTER TABLE downloads ADD COLUMN import_error TEXT;

CREATE UNIQUE INDEX media_path ON media(path);
CREATE INDEX episodes_media ON episodes(media_id);
