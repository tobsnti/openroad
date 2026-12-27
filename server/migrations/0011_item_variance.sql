-- The rolls of the white values of an item, five bits each. The items there are
-- have none and keep the values they had: the lowest of their kind.
ALTER TABLE items ADD COLUMN variance BIGINT NOT NULL DEFAULT 0
    CHECK (variance >= 0);
