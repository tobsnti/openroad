-- What elixirs strengthened an item to. A new item is at +0.
ALTER TABLE items ADD COLUMN plus SMALLINT NOT NULL DEFAULT 0 CHECK (plus BETWEEN 0 AND 255);
