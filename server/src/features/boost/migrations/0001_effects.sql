-- The effects of the items that raise what a kill gives, which run on a
-- character: the item behind each, and the second it ends at, in seconds since
-- 1970-01-01 UTC.

CREATE TABLE boost_effects (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    item_id      BIGINT  NOT NULL CHECK (item_id BETWEEN 0 AND 4294967295),
    ends_at      BIGINT  NOT NULL CHECK (ends_at >= 0),
    PRIMARY KEY (character_id, item_id)
);
