-- When a character may call its guild with the next scroll, in seconds since
-- 1970-01-01 UTC.

CREATE TABLE guild_recalls (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    again        BIGINT NOT NULL CHECK (again >= 0)
);
