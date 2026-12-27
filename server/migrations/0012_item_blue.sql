-- The blue values of an item in the order it got them: the id of the row in the
-- magicoption.txt of the user's data, then how much, and so on. The items there are
-- have none.
ALTER TABLE items ADD COLUMN blue BIGINT[] NOT NULL DEFAULT '{}'
    CHECK (cardinality(blue) % 2 = 0);
