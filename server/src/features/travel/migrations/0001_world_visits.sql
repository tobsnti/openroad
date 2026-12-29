-- When a character that was in a copy of a world may go into another copy of the worlds of
-- the same group, in seconds since 1970-01-01 UTC.

CREATE TABLE world_visits (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    world_group  INTEGER NOT NULL CHECK (world_group BETWEEN 0 AND 65535),
    ends         BIGINT  NOT NULL CHECK (ends >= 0),
    PRIMARY KEY (character_id, world_group)
);
