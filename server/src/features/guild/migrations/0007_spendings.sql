-- What a guild has spent its points on.

CREATE TABLE guild_spendings (
    id       INTEGER PRIMARY KEY,
    guild_id INTEGER NOT NULL
        REFERENCES guilds DEFERRABLE INITIALLY DEFERRED,
    -- In seconds since 1970-01-01 UTC.
    spent_at BIGINT NOT NULL CHECK (spent_at >= 0),
    -- Who spent them, by the name the character had then.
    name     TEXT NOT NULL,
    points   BIGINT NOT NULL CHECK (points BETWEEN 0 AND 4294967295),
    -- The number the wire has for what they went for.
    reason   SMALLINT NOT NULL CHECK (reason BETWEEN 0 AND 255)
);
