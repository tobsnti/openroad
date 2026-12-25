-- Who has whom as a friend: a friendship is two rows, one for each side. The name
-- and the model of a friend are in characters alone.

CREATE TABLE friends (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    friend_id    INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY (character_id, friend_id)
);
