-- How often a character went into a world of parties on the last day it did, in days since
-- 1970-01-01 UTC.

CREATE TABLE world_entries (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    world        INTEGER NOT NULL CHECK (world BETWEEN 0 AND 65535),
    day          INTEGER NOT NULL CHECK (day >= 0),
    times        INTEGER NOT NULL CHECK (times BETWEEN 0 AND 255),
    PRIMARY KEY (character_id, world)
);
