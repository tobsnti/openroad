-- What the items that call a pet have called: each has one of its own. An item is
-- named by its serial number, which it keeps wherever it goes. It is no foreign
-- key, for an item that is sold can be bought back, and its row in items is gone
-- until then.

CREATE TABLE pets (
    serial BIGINT  PRIMARY KEY CHECK (serial > 0),
    ref_id BIGINT  NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    -- Empty until its owner gives it one.
    name   TEXT    NOT NULL,
    is_out BOOLEAN NOT NULL,
    -- When its rent is over, in Unix seconds; 0 for one that is not rented.
    ends   BIGINT  NOT NULL CHECK (ends >= 0)
);
