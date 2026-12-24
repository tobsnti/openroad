-- The guilds and who is in them. A member's name, model and level are in
-- characters alone.

CREATE TABLE guilds (
    id     INTEGER PRIMARY KEY,
    name   TEXT NOT NULL UNIQUE DEFERRABLE INITIALLY DEFERRED,
    level  SMALLINT NOT NULL CHECK (level BETWEEN 1 AND 5),
    points BIGINT NOT NULL CHECK (points BETWEEN 0 AND 4294967295)
);

-- A character is in one guild at most.
CREATE TABLE guild_members (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    guild_id     INTEGER NOT NULL
        REFERENCES guilds DEFERRABLE INITIALLY DEFERRED,
    -- 0 for the master, 10 for everybody else.
    class        SMALLINT NOT NULL CHECK (class BETWEEN 0 AND 255),
    -- A bit for each right.
    permissions  BIGINT NOT NULL CHECK (permissions BETWEEN 0 AND 4294967295)
);
