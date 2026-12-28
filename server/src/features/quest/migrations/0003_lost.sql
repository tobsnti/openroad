-- The quests a character gave up and cannot take again.

CREATE TABLE lost_quests (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    quest_id     BIGINT  NOT NULL CHECK (quest_id BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, quest_id)
);
