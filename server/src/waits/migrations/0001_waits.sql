-- For what a character waits longer than five minutes: the item whose use began it, or the skill
-- whose cast did, and the second it ends at, in seconds since 1970-01-01 UTC.

CREATE TABLE waits (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    is_skill     BOOLEAN NOT NULL,
    used_id      BIGINT  NOT NULL CHECK (used_id BETWEEN 0 AND 4294967295),
    ends_at      BIGINT  NOT NULL CHECK (ends_at >= 0),
    PRIMARY KEY (character_id, is_skill, used_id)
);
