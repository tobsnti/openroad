-- The quests a character took and has not finished: how many monsters it killed
-- for each of their goals. The goals are numbered from 1, as the client does.

CREATE TABLE quest_goals (
    character_id INTEGER  NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    quest_id     BIGINT   NOT NULL CHECK (quest_id BETWEEN 0 AND 4294967295),
    goal         SMALLINT NOT NULL CHECK (goal BETWEEN 1 AND 255),
    kills        BIGINT   NOT NULL CHECK (kills BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, quest_id, goal)
);

CREATE TABLE finished_quests (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    quest_id     BIGINT  NOT NULL CHECK (quest_id BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, quest_id)
);
