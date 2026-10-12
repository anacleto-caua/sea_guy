-- What each library file carries (embedded tracks + subtitle files next to
-- it), so files without usable subtitles are flagged and fetched.
ALTER TABLE episodes ADD COLUMN subs TEXT;        -- "eng,eng:signs,und"; :signs = Signs & Songs only
ALTER TABLE episodes ADD COLUMN audio TEXT;       -- "jpn,eng"
ALTER TABLE episodes ADD COLUMN subs_for TEXT;    -- the file_path those were read from
ALTER TABLE episodes ADD COLUMN subs_fetch TEXT;  -- automatic download: 'ok', or why it didn't happen
