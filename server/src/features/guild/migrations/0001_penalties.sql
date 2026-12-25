-- When the penalty of a character ends that left a guild, in seconds since
-- 1970-01-01 UTC.

CREATE TABLE guild_penalties (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    ends         BIGINT NOT NULL CHECK (ends >= 0)
);
