-- How far an account may go as a game master. One without a row may nothing.

CREATE TABLE gm_levels (
    account_id INTEGER PRIMARY KEY
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    level      SMALLINT NOT NULL CHECK (level BETWEEN 1 AND 6)
);
