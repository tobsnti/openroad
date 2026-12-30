-- The level of a character's berserk. One without a row has none.

CREATE TABLE berserk_levels (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    level        SMALLINT NOT NULL CHECK (level BETWEEN 1 AND 6)
);
