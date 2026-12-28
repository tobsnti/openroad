-- The crests of the guilds, and those of the unions by their master guild. A row stays when its
-- crest is deleted, for the next one has to get another revision.

CREATE TABLE guild_crests (
    guild_id INTEGER NOT NULL
        REFERENCES guilds DEFERRABLE INITIALLY DEFERRED,
    of_union BOOLEAN NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    -- 16 by 16 places in the palette of Windows, the lowest row first; empty for a deleted one.
    picture  BIGINT[] NOT NULL CHECK (cardinality(picture) IN (0, 256)),
    PRIMARY KEY (guild_id, of_union)
);
