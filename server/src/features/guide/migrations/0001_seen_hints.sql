-- Which hints for new players a character has seen. One without a row has seen none.
CREATE TABLE seen_hints (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    -- A bit for each of the 28.
    hints        INTEGER NOT NULL CHECK (hints BETWEEN 0 AND 268435455)
);
