-- An item can lie in the bag of a pet too: place 4, and the pet's number is its
-- owner. The pets are the table of a module, as the guilds are.
ALTER TABLE items
    DROP CONSTRAINT items_place_check,
    ADD CONSTRAINT items_place_check CHECK (place BETWEEN 0 AND 4);
