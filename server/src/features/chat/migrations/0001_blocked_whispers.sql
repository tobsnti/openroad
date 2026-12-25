-- Whose whispers a character does not hear. A name need not be a character's.

CREATE TABLE blocked_whispers (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    name         TEXT    NOT NULL,
    PRIMARY KEY (character_id, name)
);
