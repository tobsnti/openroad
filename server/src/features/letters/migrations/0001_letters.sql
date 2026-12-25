-- The letters a character has. The sender is no reference: a letter stays when
-- the character that wrote it is erased.

CREATE TABLE letters (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    -- The newest letter has the highest.
    number       INTEGER NOT NULL CHECK (number > 0),
    sender       TEXT    NOT NULL,
    ref_id       BIGINT  NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    -- In seconds since 1970.
    sent_at      BIGINT  NOT NULL CHECK (sent_at >= 0),
    body         TEXT    NOT NULL,
    is_read      BOOLEAN NOT NULL,
    PRIMARY KEY (character_id, number)
);
