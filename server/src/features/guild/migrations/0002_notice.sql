-- The notice the members read: its title and its text.

ALTER TABLE guilds
    ADD COLUMN notice  TEXT NOT NULL DEFAULT '',
    ADD COLUMN message TEXT NOT NULL DEFAULT '';
