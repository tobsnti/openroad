-- The safe trades of a trader.

ALTER TABLE careers
    -- Whether it has one now.
    ADD COLUMN safe_trade        BOOLEAN  NOT NULL DEFAULT FALSE,
    -- How many it began on the day after, which is counted since 1970.
    ADD COLUMN safe_trades_begun SMALLINT NOT NULL DEFAULT 0
        CHECK (safe_trades_begun BETWEEN 0 AND 255),
    ADD COLUMN safe_trades_day   BIGINT   NOT NULL DEFAULT 0
        CHECK (safe_trades_day BETWEEN 0 AND 4294967295);
