-- The id of the character that bought a good which goes from town to town, 0 for
-- nobody. What lies in the bag of a transport now counts as its owner's.
ALTER TABLE items ADD COLUMN bought_by BIGINT NOT NULL DEFAULT 0
    CHECK (bought_by BETWEEN 0 AND 4294967295);
UPDATE items SET bought_by = owner WHERE place = 6;
