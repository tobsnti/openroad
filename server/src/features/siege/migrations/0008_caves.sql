-- How often the caves of the fortresses, by their ids in siegefortress.txt, were opened on the day
-- they were last opened on, which is counted in days since 1970-01-01.

CREATE TABLE siege_caves (
    fortress_id INTEGER PRIMARY KEY,
    day         INTEGER NOT NULL,
    openings    SMALLINT NOT NULL
);
