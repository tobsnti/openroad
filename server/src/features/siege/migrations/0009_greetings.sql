-- What the guilds that hold the fortresses write on them, by their ids in siegefortress.txt, and
-- whether no guild may write anything on this one. A fortress without either may have no row.

CREATE TABLE siege_greetings (
    fortress_id  INTEGER PRIMARY KEY,
    text         TEXT NOT NULL,
    is_forbidden BOOLEAN NOT NULL
);
