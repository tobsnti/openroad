-- An item can lie with the merchant of the consignment too: place 5, and the
-- number of the good is its owner. The goods are the table of a module.
ALTER TABLE items
    DROP CONSTRAINT items_place_check,
    ADD CONSTRAINT items_place_check CHECK (place BETWEEN 0 AND 5);
