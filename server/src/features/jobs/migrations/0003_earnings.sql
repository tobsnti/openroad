-- What a character earned for the job it has, for the lists of the best.

ALTER TABLE careers
    -- The week it was counted in, since 1970.
    ADD COLUMN earnings_week    BIGINT NOT NULL DEFAULT 0
        CHECK (earnings_week BETWEEN 0 AND 4294967295),
    -- In that week ...
    ADD COLUMN earned_this_week BIGINT NOT NULL DEFAULT 0
        CHECK (earned_this_week BETWEEN 0 AND 2000000000),
    -- ... and in the one before.
    ADD COLUMN earned_last_week BIGINT NOT NULL DEFAULT 0
        CHECK (earned_last_week BETWEEN 0 AND 2000000000);
