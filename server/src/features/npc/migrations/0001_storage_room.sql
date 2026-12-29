-- How many slots the storage of an account has more than at first. One without a
-- row has none.

CREATE TABLE storage_room (
    account_id INTEGER PRIMARY KEY
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    added      SMALLINT NOT NULL CHECK (added BETWEEN 1 AND 60)
);
