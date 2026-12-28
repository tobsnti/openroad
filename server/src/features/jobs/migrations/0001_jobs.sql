-- What a character has to do with the jobs. One without a row never joined a guild.

CREATE TABLE careers (
    character_id      INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    -- 1 trader, 2 thief, 3 hunter; 0 between two guilds.
    job               SMALLINT NOT NULL CHECK (job BETWEEN 0 AND 3),
    -- Empty until the character takes one. No two have the same.
    alias             TEXT     NOT NULL,
    -- Until when it may join no guild, in seconds since 1970.
    barred_until      BIGINT   NOT NULL CHECK (barred_until >= 0),
    -- How far it came in each job, level 0 in one it never had.
    trader_level      SMALLINT NOT NULL CHECK (trader_level BETWEEN 0 AND 7),
    trader_experience BIGINT   NOT NULL CHECK (trader_experience BETWEEN 0 AND 4294967295),
    thief_level       SMALLINT NOT NULL CHECK (thief_level BETWEEN 0 AND 7),
    thief_experience  BIGINT   NOT NULL CHECK (thief_experience BETWEEN 0 AND 4294967295),
    hunter_level      SMALLINT NOT NULL CHECK (hunter_level BETWEEN 0 AND 7),
    hunter_experience BIGINT   NOT NULL CHECK (hunter_experience BETWEEN 0 AND 4294967295)
);

CREATE UNIQUE INDEX career_aliases ON careers (lower(alias)) WHERE alias <> '';
