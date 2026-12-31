-- When the time of an awakened devil's spirit is over, in seconds since 1970. No item there is
-- was awakened.
ALTER TABLE items ADD COLUMN awake_until BIGINT NOT NULL DEFAULT 0
    CHECK (awake_until >= 0);
