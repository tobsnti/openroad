-- What a character carries and what an account stores (S9, studio decision
-- 0023 E6). An item is its slot, its itemdata ref and its stack count (1 for
-- an item that does not stack); plus, durability and options are not kept,
-- as the server hands out every item new of its kind.

-- A character's items: the inventory (worn slots 0 to 12, the bag from 13 on)
-- and, apart, the avatar slots.
CREATE TABLE character_items (
    character_id INTEGER NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    avatar       BOOLEAN NOT NULL,
    slot         SMALLINT NOT NULL CHECK (slot BETWEEN 0 AND 255),
    ref_id       BIGINT NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    count        INTEGER NOT NULL CHECK (count BETWEEN 1 AND 65535),
    PRIMARY KEY (character_id, avatar, slot)
);

-- An account's storage: its gold, and its items from slot 0 on. The vSRO
-- database keeps the storage per account, not per character.
CREATE TABLE storages (
    account_id INTEGER PRIMARY KEY REFERENCES accounts (id),
    gold       BIGINT NOT NULL CHECK (gold >= 0)
);

CREATE TABLE storage_items (
    account_id INTEGER NOT NULL REFERENCES accounts (id),
    slot       SMALLINT NOT NULL CHECK (slot BETWEEN 0 AND 255),
    ref_id     BIGINT NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    count      INTEGER NOT NULL CHECK (count BETWEEN 1 AND 65535),
    PRIMARY KEY (account_id, slot)
);
