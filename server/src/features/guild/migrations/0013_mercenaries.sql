-- What the mercenaries of a guild are good at, two of four bits at most (0x7259).

ALTER TABLE guilds
    ADD COLUMN mercenaries SMALLINT NOT NULL DEFAULT 0 CHECK (mercenaries BETWEEN 0 AND 15);
