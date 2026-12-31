-- What the smith of a fortress, or its trainer (training), has been ordered to make, by the ids in
-- siegefortress.txt and itemdata. count is what has not been taken yet, and done_at is in seconds
-- since 1970.

CREATE TABLE siege_orders (
    fortress_id INTEGER NOT NULL,
    training    BOOLEAN NOT NULL,
    ref_id      INTEGER NOT NULL,
    count       INTEGER NOT NULL,
    done_at     BIGINT NOT NULL,
    PRIMARY KEY (fortress_id, training)
);
