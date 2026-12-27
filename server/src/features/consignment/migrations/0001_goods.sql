-- What the accounts left with the merchant of the consignment. The seller is no
-- reference: a good stays when the character that left it is erased.

CREATE TABLE consignment_goods (
    number      INTEGER  PRIMARY KEY CHECK (number > 0),
    account_id  INTEGER  NOT NULL REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    seller      TEXT     NOT NULL,
    ref_id      BIGINT   NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    pieces      INTEGER  NOT NULL CHECK (pieces > 0),
    price       BIGINT   NOT NULL CHECK (price > 0),
    deposit     BIGINT   NOT NULL CHECK (deposit >= 0),
    selling_fee BIGINT   NOT NULL CHECK (selling_fee BETWEEN 0 AND price),
    -- 0 for sale, 1 sold, 2 not sold in time.
    state       SMALLINT NOT NULL CHECK (state BETWEEN 0 AND 2),
    -- When the state ends, in seconds since 1970.
    ends        BIGINT   NOT NULL CHECK (ends >= 0)
);

-- The good once more, for the database to see that it exists.
ALTER TABLE items
    ADD COLUMN good_number INTEGER GENERATED ALWAYS AS (CASE WHEN place = 5 THEN owner END) STORED
        REFERENCES consignment_goods DEFERRABLE INITIALLY DEFERRED;
