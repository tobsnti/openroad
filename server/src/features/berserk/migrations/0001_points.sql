-- The berserk points of a character. One without a row has none.

CREATE TABLE berserk_points (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    points       SMALLINT NOT NULL CHECK (points BETWEEN 1 AND 5)
);
