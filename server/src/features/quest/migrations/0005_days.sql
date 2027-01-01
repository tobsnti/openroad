-- The day on which a character last finished a quest, counted from 1970-01-01. Of those that it
-- finished before nobody knows.

ALTER TABLE finished_quests
    ADD COLUMN day BIGINT NOT NULL DEFAULT 0 CHECK (day BETWEEN 0 AND 4294967295);
