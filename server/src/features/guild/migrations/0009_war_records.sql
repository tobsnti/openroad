-- What a member has done in the wars of its guild: the points it won, and how often it
-- killed one of the others or was killed by one.

ALTER TABLE guild_members
    ADD COLUMN contribution BIGINT NOT NULL DEFAULT 0
        CHECK (contribution BETWEEN 0 AND 4294967295),
    ADD COLUMN war_kills BIGINT NOT NULL DEFAULT 0
        CHECK (war_kills BETWEEN 0 AND 4294967295),
    ADD COLUMN war_deaths BIGINT NOT NULL DEFAULT 0
        CHECK (war_deaths BETWEEN 0 AND 4294967295);
