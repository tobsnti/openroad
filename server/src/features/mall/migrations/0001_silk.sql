-- The silk of the accounts. One without a row has none.

CREATE TABLE mall_silk (
    account_id INTEGER PRIMARY KEY
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    own        BIGINT NOT NULL CHECK (own BETWEEN 0 AND 4294967295),
    gift       BIGINT NOT NULL CHECK (gift BETWEEN 0 AND 4294967295),
    points     BIGINT NOT NULL CHECK (points BETWEEN 0 AND 4294967295)
);

-- When an account got silk, and how much.

CREATE TABLE mall_silk_grants (
    id         INTEGER PRIMARY KEY,
    account_id INTEGER  NOT NULL
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    -- 0 own silk, 1 gift silk, 2 points.
    kind       SMALLINT NOT NULL CHECK (kind BETWEEN 0 AND 2),
    amount     BIGINT   NOT NULL CHECK (amount BETWEEN 1 AND 4294967295),
    -- In seconds since 1970.
    granted_at BIGINT   NOT NULL CHECK (granted_at >= 0)
);
