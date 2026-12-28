-- What the members of an academy put by of what they hunt, and what they gave each other.

CREATE TABLE academy_points (
    character_id INTEGER NOT NULL
        REFERENCES academy_members DEFERRABLE INITIALLY DEFERRED,
    -- Who gave them. What an apprentice puts by itself has its own id here.
    giver_id     INTEGER NOT NULL
        REFERENCES academy_members DEFERRABLE INITIALLY DEFERRED,
    points       BIGINT NOT NULL CHECK (points BETWEEN 0 AND 4294967295),
    -- In seconds since 1970-01-01 UTC.
    since        BIGINT NOT NULL CHECK (since >= 0),
    PRIMARY KEY (character_id, giver_id)
);
