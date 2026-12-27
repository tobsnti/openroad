-- How often a character finished a quest. Until now each could be done once.

ALTER TABLE finished_quests
    ADD COLUMN times BIGINT NOT NULL DEFAULT 1 CHECK (times BETWEEN 1 AND 4294967295);
