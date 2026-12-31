-- The country of a character with an alias, which its row in the lists of the best shows.

ALTER TABLE careers
    ADD COLUMN origin SMALLINT NOT NULL DEFAULT 0 CHECK (origin BETWEEN 0 AND 1);
