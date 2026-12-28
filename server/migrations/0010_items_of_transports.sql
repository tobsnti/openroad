-- An item can lie in the bag of a transport too: place 6, and its owner there is the
-- character that the transport belongs to. The transports are the table of a module,
-- as the pets are.
ALTER TABLE items
    DROP CONSTRAINT items_place_check,
    ADD CONSTRAINT items_place_check CHECK (place BETWEEN 0 AND 6);
