-- An item can lie in the storage of a guild too: place 3, and the guild's number
-- is its owner. The guilds are the table of a module, which adds the column by
-- which the database sees that the guild exists.
ALTER TABLE items
    DROP CONSTRAINT items_place_check,
    ADD CONSTRAINT items_place_check CHECK (place BETWEEN 0 AND 3);
