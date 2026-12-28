-- The post of a member in the war for a fortress, a bit. The master (class 0) has the first.

ALTER TABLE guild_members
    ADD COLUMN siege_post SMALLINT NOT NULL DEFAULT 0
        CHECK (siege_post BETWEEN 0 AND 255);

UPDATE guild_members SET siege_post = 1 WHERE class = 0;
