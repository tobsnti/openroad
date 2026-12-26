-- The points a member has given its guild.

ALTER TABLE guild_members
    ADD COLUMN points BIGINT NOT NULL DEFAULT 0 CHECK (points BETWEEN 0 AND 4294967295);
