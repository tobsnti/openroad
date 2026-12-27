-- What a guild has in its storage: gold, and the items at place 3.

ALTER TABLE guilds
    ADD COLUMN gold BIGINT NOT NULL DEFAULT 0 CHECK (gold >= 0);

-- The guild once more, for the database to see that it exists.
ALTER TABLE items
    ADD COLUMN guild_id INTEGER GENERATED ALWAYS AS (CASE WHEN place = 3 THEN owner END) STORED
        REFERENCES guilds DEFERRABLE INITIALLY DEFERRED;
