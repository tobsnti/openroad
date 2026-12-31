-- Who works for the guilds that hold the fortresses, by their ids in siegefortress.txt: a bit each,
-- 1 for the war aide, 2 for the smith, 4 for the trainer. A fortress without helpers has no row.

CREATE TABLE siege_helpers (
    fortress_id INTEGER PRIMARY KEY,
    hired       SMALLINT NOT NULL
);
