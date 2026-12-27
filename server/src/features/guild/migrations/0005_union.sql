-- The union a guild is in, by the number of the union's master guild; 0 is none.

ALTER TABLE guilds
    ADD COLUMN union_id INTEGER NOT NULL DEFAULT 0 CHECK (union_id >= 0);
