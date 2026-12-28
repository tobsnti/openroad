-- The transport of a character, which carries goods for it: one at most. What it carries
-- lies in the table of all items, at place 6.
CREATE TABLE transports (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    ref_id       BIGINT  NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    -- What it has left of its HP.
    hp           BIGINT  NOT NULL CHECK (hp BETWEEN 1 AND 4294967295)
);

-- Its owner once more, for the database to see that this one has a transport.
ALTER TABLE items
    ADD COLUMN transport_owner INTEGER GENERATED ALWAYS AS (CASE WHEN place = 6 THEN owner END) STORED
        REFERENCES transports DEFERRABLE INITIALLY DEFERRED;
