-- On which day of the world an NPC last handed over to a character more of what it paid for a quest.

CREATE TABLE quest_refills (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    quest_id     BIGINT  NOT NULL CHECK (quest_id BETWEEN 0 AND 4294967295),
    day          BIGINT  NOT NULL CHECK (day BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, quest_id)
);
