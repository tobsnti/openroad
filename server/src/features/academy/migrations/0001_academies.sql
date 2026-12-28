-- The academies and who is in them. A member's name, model and levels are in
-- characters alone.

CREATE TABLE academies (
    id      INTEGER PRIMARY KEY,
    -- In seconds since 1970-01-01 UTC.
    founded BIGINT NOT NULL CHECK (founded >= 0),
    -- The notice, its title and its text.
    title   TEXT NOT NULL,
    notice  TEXT NOT NULL
);

-- A character is in one academy at most.
CREATE TABLE academy_members (
    character_id    INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    academy_id      INTEGER NOT NULL
        REFERENCES academies DEFERRABLE INITIALLY DEFERRED,
    -- 0 for the leader, 1 for a guardian, 2 for an apprentice.
    role            SMALLINT NOT NULL CHECK (role BETWEEN 0 AND 2),
    joined_at_level SMALLINT NOT NULL CHECK (joined_at_level BETWEEN 1 AND 255),
    -- In seconds since 1970-01-01 UTC.
    joined          BIGINT NOT NULL CHECK (joined >= 0)
);
