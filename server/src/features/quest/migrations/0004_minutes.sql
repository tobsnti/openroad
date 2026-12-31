-- How many minutes a character has left for a quest that it took, if that has a limit.

CREATE TABLE quest_minutes (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    quest_id     BIGINT  NOT NULL CHECK (quest_id BETWEEN 0 AND 4294967295),
    minutes      BIGINT  NOT NULL CHECK (minutes BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, quest_id)
);
