-- The ticket of the item mall that runs for a character: which item it was, and when its
-- time is over, in seconds since 1970.

CREATE TABLE consignment_tickets (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    ref_id       BIGINT  NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    ends         BIGINT  NOT NULL CHECK (ends BETWEEN 0 AND 4294967295)
);
