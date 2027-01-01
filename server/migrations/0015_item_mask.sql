-- The monster whose essence an item holds, by its id in characterdata: who uses it goes about as
-- one like it. No item there is holds any.
ALTER TABLE items ADD COLUMN mask BIGINT NOT NULL DEFAULT 0
    CHECK (mask >= 0);
