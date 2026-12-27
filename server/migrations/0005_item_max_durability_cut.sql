-- How many percent of its durability an item lost for good. A new item lost none.
ALTER TABLE items ADD COLUMN max_durability_cut SMALLINT NOT NULL DEFAULT 0
    CHECK (max_durability_cut BETWEEN 0 AND 99);
