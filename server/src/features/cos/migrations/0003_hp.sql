-- What a pet has left of its HP, 0 for a dead one. The pets that are there already get
-- more than any has: one that comes up has no more than its model.
ALTER TABLE pets
    ADD COLUMN hp INTEGER NOT NULL DEFAULT 2147483647 CHECK (hp >= 0);
ALTER TABLE pets ALTER COLUMN hp DROP DEFAULT;
