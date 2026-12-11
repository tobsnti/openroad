-- What a character has learned, and the highest level it reached (S10,
-- studio decision 0025 E6). The original's STR balance reckons with that
-- level rather than the current one.
ALTER TABLE characters ADD COLUMN max_level SMALLINT NOT NULL DEFAULT 0
    CHECK (max_level BETWEEN 0 AND 255);
UPDATE characters SET max_level = level;

-- A character's skills by skilldata id; a skill's next level replaces it.
CREATE TABLE skills (
    character_id INTEGER NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    skill_id     BIGINT NOT NULL CHECK (skill_id BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, skill_id)
);
