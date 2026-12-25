-- How much of an item's durability is gone. A new item has lost nothing.
ALTER TABLE items ADD COLUMN wear BIGINT NOT NULL DEFAULT 0 CHECK (wear BETWEEN 0 AND 4294967295);
