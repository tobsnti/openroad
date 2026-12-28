-- What a growth pet has of the EXP of its level, and how full it is, of 10,000. Its level is
-- its model (ref_id).
ALTER TABLE pets
    ADD COLUMN exp BIGINT NOT NULL DEFAULT 0 CHECK (exp >= 0),
    ADD COLUMN hgp INTEGER NOT NULL DEFAULT 10000 CHECK (hgp BETWEEN 0 AND 10000);
ALTER TABLE pets
    ALTER COLUMN exp DROP DEFAULT,
    ALTER COLUMN hgp DROP DEFAULT;
