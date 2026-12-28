-- What its guild owes a thief or a hunter until it comes and takes it.

ALTER TABLE careers
    ADD COLUMN reward BIGINT NOT NULL DEFAULT 0 CHECK (reward BETWEEN 0 AND 2000000000);
