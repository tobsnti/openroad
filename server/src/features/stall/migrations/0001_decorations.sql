-- The decoration of the stall of a character: the item of the item mall that it used last, whose
-- model the stall stands in.

CREATE TABLE stall_decorations (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    ref_id       BIGINT  NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295)
);
