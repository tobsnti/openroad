-- The skill of the potion that works on a pet, 0 without one, and when that is over, in Unix
-- seconds.
ALTER TABLE pets
    ADD COLUMN potion INTEGER NOT NULL DEFAULT 0 CHECK (potion >= 0),
    ADD COLUMN potion_ends BIGINT NOT NULL DEFAULT 0 CHECK (potion_ends >= 0);
ALTER TABLE pets
    ALTER COLUMN potion DROP DEFAULT,
    ALTER COLUMN potion_ends DROP DEFAULT;
