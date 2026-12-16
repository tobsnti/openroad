-- The saved points kind 5 of 0x705A takes a character back to (studio
-- decision 0028): where it last returned from with a return scroll and where
-- it last died. Region 0 is no point, as the original keeps it.
ALTER TABLE characters
    ADD COLUMN returned_region INTEGER NOT NULL DEFAULT 0
        CHECK (returned_region BETWEEN 0 AND 65535),
    ADD COLUMN returned_x REAL NOT NULL DEFAULT 0,
    ADD COLUMN returned_y REAL NOT NULL DEFAULT 0,
    ADD COLUMN returned_z REAL NOT NULL DEFAULT 0,
    ADD COLUMN died_region INTEGER NOT NULL DEFAULT 0
        CHECK (died_region BETWEEN 0 AND 65535),
    ADD COLUMN died_x REAL NOT NULL DEFAULT 0,
    ADD COLUMN died_y REAL NOT NULL DEFAULT 0,
    ADD COLUMN died_z REAL NOT NULL DEFAULT 0;
