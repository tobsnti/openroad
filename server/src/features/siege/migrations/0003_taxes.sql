-- What the fortresses put on top of the prices in their towns, in percent, and the gold that came
-- in, by their ids in siegefortress.txt. A fortress without a tax and without gold has no row.

CREATE TABLE siege_taxes (
    fortress_id INTEGER PRIMARY KEY,
    percent     SMALLINT NOT NULL,
    chest       BIGINT NOT NULL
);
