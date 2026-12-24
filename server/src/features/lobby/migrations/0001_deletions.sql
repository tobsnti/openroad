-- The deleted characters that their players can still take back, and when they
-- were deleted, in seconds since 1970. After 7 days the character is erased and
-- its row here with it.
CREATE TABLE deletions (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    account_id   INTEGER NOT NULL
        REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    deleted_at   BIGINT NOT NULL CHECK (deleted_at >= 0)
);
