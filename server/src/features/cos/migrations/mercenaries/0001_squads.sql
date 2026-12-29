-- The soldiers that the master of a guild called: their model, until when they stay, until when
-- no more may be called, and what each of them has left of its HP while the master is out of the
-- world. A row stays as long as one of the two times is not over.
CREATE TABLE cos_squads (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    ref_id       BIGINT   NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    -- In Unix seconds; 0 once they are gone.
    ends         BIGINT   NOT NULL CHECK (ends >= 0),
    locked_until BIGINT   NOT NULL CHECK (locked_until >= 0),
    away         BIGINT[] NOT NULL
);
