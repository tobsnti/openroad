-- The wars of the guilds.

CREATE TABLE guild_wars (
    id              INTEGER PRIMARY KEY,
    -- The guild that declared the war, and the one that took it on.
    declarer        INTEGER NOT NULL
        REFERENCES guilds DEFERRABLE INITIALLY DEFERRED,
    defender        INTEGER NOT NULL
        REFERENCES guilds DEFERRABLE INITIALLY DEFERRED,
    -- What the members of each have won.
    declarer_points BIGINT NOT NULL CHECK (declarer_points BETWEEN 0 AND 4294967295),
    defender_points BIGINT NOT NULL CHECK (defender_points BETWEEN 0 AND 4294967295),
    -- The number the wire has for the points that win the war at once.
    goal            SMALLINT NOT NULL CHECK (goal BETWEEN 0 AND 255),
    -- The gold the winner gets.
    prize           BIGINT NOT NULL CHECK (prize BETWEEN 0 AND 4294967295),
    -- In seconds since 1970-01-01 UTC, 0 for a war without an end.
    ends            BIGINT NOT NULL CHECK (ends >= 0),
    CHECK (declarer <> defender)
);

-- The gold a guild has won in wars and its master has not fetched.
ALTER TABLE guilds
    ADD COLUMN prize BIGINT NOT NULL DEFAULT 0 CHECK (prize BETWEEN 0 AND 4294967295);
