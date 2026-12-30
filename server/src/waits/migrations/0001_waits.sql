-- For what a character waits longer than five minutes: the item whose use began it, and the
-- second it ends at, in seconds since 1970-01-01 UTC.

CREATE TABLE item_waits (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    item_id      BIGINT  NOT NULL CHECK (item_id BETWEEN 0 AND 4294967295),
    ends_at      BIGINT  NOT NULL CHECK (ends_at >= 0),
    PRIMARY KEY (character_id, item_id)
);
