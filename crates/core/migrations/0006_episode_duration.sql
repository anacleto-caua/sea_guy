-- Length reported by the player, so partial progress can be shown as a fraction.
ALTER TABLE episodes ADD COLUMN duration_s REAL;
