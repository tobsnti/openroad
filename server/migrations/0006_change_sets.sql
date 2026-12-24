-- The store is written by change sets, one transaction each, in order (ADR
-- 0018). The server gives out the ids itself, so that a later change set can
-- name a row before the earlier one is written.
ALTER TABLE accounts ALTER COLUMN id DROP IDENTITY;
ALTER TABLE characters ALTER COLUMN id DROP IDENTITY;

-- What has been given out so far, one row: the number of the last change set,
-- the last account's id and the last character's. Every change set moves its
-- number on by one from where the server knows it to be. So a second server on
-- this database ends at its first change set, before it does harm.
CREATE TABLE counters (
    change_set BIGINT PRIMARY KEY,
    account    INTEGER NOT NULL,
    character  INTEGER NOT NULL
);
INSERT INTO counters VALUES (
    0,
    (SELECT coalesce(max(id), 0) FROM accounts),
    (SELECT coalesce(max(id), 0) FROM characters)
);

-- Every account has a storage from its beginning.
INSERT INTO storages (account_id, gold)
    SELECT id, 0 FROM accounts ON CONFLICT DO NOTHING;

-- A change set names rows in any order, so what one row says of another is
-- checked when the transaction ends.
ALTER TABLE characters ALTER CONSTRAINT characters_account_id_fkey
    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE masteries ALTER CONSTRAINT masteries_character_id_fkey
    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE skills ALTER CONSTRAINT skills_character_id_fkey
    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE character_items ALTER CONSTRAINT character_items_character_id_fkey
    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE storages ALTER CONSTRAINT storages_account_id_fkey
    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE storage_items ALTER CONSTRAINT storage_items_account_id_fkey
    DEFERRABLE INITIALLY DEFERRED;
