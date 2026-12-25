-- The buffs of the scrolls a character used: the skill of each and how long it
-- still runs.

CREATE TABLE lasting_buffs (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    skill_id     BIGINT  NOT NULL CHECK (skill_id BETWEEN 0 AND 4294967295),
    left_ms      BIGINT  NOT NULL CHECK (left_ms BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, skill_id)
);
