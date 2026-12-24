-- What the core of the server keeps: accounts, characters and items (ADR 0018).
--
-- Unsigned wire fields are stored in the next wider signed type and checked to
-- their wire range, so a value the client cannot receive cannot be stored
-- either. The two u64 fields (exp, gold) are BIGINT: values beyond 2^63 cannot
-- be stored, far above what the game reaches.
--
-- The server gives out the ids and the serial numbers, so that a change set can
-- name a row that still waits to be written. A change set names its rows in any
-- order: what one row says of others is checked when the transaction ends.

CREATE TABLE accounts (
    id            INTEGER PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE DEFERRABLE INITIALLY DEFERRED,
    -- argon2id, as a PHC string
    password_hash TEXT NOT NULL
);

CREATE TABLE characters (
    id              INTEGER PRIMARY KEY,
    account_id      INTEGER NOT NULL
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    name            TEXT NOT NULL UNIQUE DEFERRABLE INITIALLY DEFERRED,
    ref_id          BIGINT NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    scale           SMALLINT NOT NULL CHECK (scale BETWEEN 0 AND 255),
    level           SMALLINT NOT NULL CHECK (level BETWEEN 0 AND 255),
    -- The highest level it reached: the original's STR balance reckons with it
    -- (studio decision 0025 E6).
    max_level       SMALLINT NOT NULL CHECK (max_level BETWEEN 0 AND 255),
    exp             BIGINT NOT NULL CHECK (exp >= 0),
    skill_exp       BIGINT NOT NULL CHECK (skill_exp BETWEEN 0 AND 4294967295),
    gold            BIGINT NOT NULL CHECK (gold >= 0),
    skill_points    BIGINT NOT NULL CHECK (skill_points BETWEEN 0 AND 4294967295),
    strength        INTEGER NOT NULL CHECK (strength BETWEEN 0 AND 65535),
    intellect       INTEGER NOT NULL CHECK (intellect BETWEEN 0 AND 65535),
    stat_points     INTEGER NOT NULL CHECK (stat_points BETWEEN 0 AND 65535),
    hp              BIGINT NOT NULL CHECK (hp BETWEEN 0 AND 4294967295),
    mp              BIGINT NOT NULL CHECK (mp BETWEEN 0 AND 4294967295),
    inventory_size  SMALLINT NOT NULL CHECK (inventory_size BETWEEN 0 AND 255),
    region          INTEGER NOT NULL CHECK (region BETWEEN 0 AND 65535),
    x               REAL NOT NULL,
    y               REAL NOT NULL,
    z               REAL NOT NULL,
    heading         INTEGER NOT NULL CHECK (heading BETWEEN 0 AND 65535),
    -- The gate building it returns to, by its ref, as the original keeps it
    -- (0x7059, studio decision 0028).
    return_point    BIGINT NOT NULL CHECK (return_point BETWEEN 0 AND 4294967295),
    -- The saved points kind 5 of 0x705A takes it back to (studio decision 0028):
    -- where it last returned from with a return scroll and where it last died.
    -- Region 0 is no point, as the original keeps it.
    returned_region INTEGER NOT NULL CHECK (returned_region BETWEEN 0 AND 65535),
    returned_x      REAL NOT NULL,
    returned_y      REAL NOT NULL,
    returned_z      REAL NOT NULL,
    died_region     INTEGER NOT NULL CHECK (died_region BETWEEN 0 AND 65535),
    died_x          REAL NOT NULL,
    died_y          REAL NOT NULL,
    died_z          REAL NOT NULL
);

-- The lobby lists an account's characters in the order they were made.
CREATE INDEX characters_of_account ON characters (account_id, id);

CREATE TABLE masteries (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    mastery_id   BIGINT NOT NULL CHECK (mastery_id BETWEEN 0 AND 4294967295),
    level        SMALLINT NOT NULL CHECK (level BETWEEN 0 AND 255),
    PRIMARY KEY (character_id, mastery_id)
);

-- A character's skills by skilldata id; a skill's next level replaces it.
CREATE TABLE skills (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    skill_id     BIGINT NOT NULL CHECK (skill_id BETWEEN 0 AND 4294967295),
    PRIMARY KEY (character_id, skill_id)
);

-- An account's storage, which it has from its beginning. The vSRO database
-- keeps it per account, not per character.
CREATE TABLE storages (
    account_id INTEGER PRIMARY KEY
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    gold       BIGINT NOT NULL CHECK (gold >= 0)
);

-- Every item there is, once, under the serial number it got when it was made
-- and keeps wherever it goes. `place` is a character's inventory (0: worn in the
-- slots 0 to 12, the bag from 13 on), its avatar slots (1) or an account's
-- storage (2); the owner is that character or account. As a slot holds one
-- item, the database itself refuses an item that is doubled. Plus, durability
-- and options are not kept: the server hands out every item new of its kind.
CREATE TABLE items (
    serial       BIGINT PRIMARY KEY CHECK (serial > 0),
    place        SMALLINT NOT NULL CHECK (place BETWEEN 0 AND 2),
    owner        INTEGER NOT NULL,
    slot         SMALLINT NOT NULL CHECK (slot BETWEEN 0 AND 255),
    ref_id       BIGINT NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    -- 1 for an item that does not stack
    count        INTEGER NOT NULL CHECK (count BETWEEN 1 AND 65535),
    -- The owner once more, for the database to see that it exists.
    character_id INTEGER GENERATED ALWAYS AS (CASE WHEN place < 2 THEN owner END) STORED
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    account_id   INTEGER GENERATED ALWAYS AS (CASE WHEN place = 2 THEN owner END) STORED
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    UNIQUE (place, owner, slot) DEFERRABLE INITIALLY DEFERRED
);

-- What has been given out so far, one row: the number of the last change set,
-- the last account's id, the last character's and the last item's serial
-- number. Every change set moves its number on by one from where the server
-- knows it to be. So a second server on this database ends at its first change
-- set, before it does harm.
CREATE TABLE counters (
    change_set BIGINT PRIMARY KEY,
    account    INTEGER NOT NULL,
    character  INTEGER NOT NULL,
    item       BIGINT NOT NULL
);
INSERT INTO counters VALUES (0, 0, 0, 0);
