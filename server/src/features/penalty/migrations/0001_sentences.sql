-- What an account may not do for a while: 1 log in, 3 trade, 4 speak, by the original's numbers.
-- A row whose time is up stays until the next sentence of its kind.

CREATE TABLE sentences (
    account_id INTEGER  NOT NULL
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    penalty    SMALLINT NOT NULL CHECK (penalty IN (1, 3, 4)),
    -- In seconds since 1970-01-01 UTC.
    ends       BIGINT   NOT NULL,
    reason     TEXT     NOT NULL,
    PRIMARY KEY (account_id, penalty)
);
