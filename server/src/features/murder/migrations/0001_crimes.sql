-- What a character has done to others that were no foes of its. One without a row did nothing,
-- or nothing that is not forgiven.

CREATE TABLE crimes (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    -- The penalty points: with any it is a murderer.
    points       INTEGER  NOT NULL CHECK (points BETWEEN 0 AND 200000),
    -- The murders that are not forgiven yet.
    murders      SMALLINT NOT NULL CHECK (murders BETWEEN 0 AND 15),
    -- When the next of them is, in seconds since 1970; 0 while there are points.
    forgiven_at  BIGINT   NOT NULL CHECK (forgiven_at >= 0),
    -- How many it did on the day after, which is counted since 1970.
    today        SMALLINT NOT NULL CHECK (today BETWEEN 0 AND 15),
    day          BIGINT   NOT NULL CHECK (day BETWEEN 0 AND 4294967295)
);
