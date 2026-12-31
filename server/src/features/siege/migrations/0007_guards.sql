-- The guards that guilds have put into the fortresses, by a number of their own. ref_id is a row of
-- characterdata, and x, y and z are in units from the corner of the region.

CREATE TABLE siege_guards (
    guard_id    INTEGER PRIMARY KEY,
    fortress_id INTEGER NOT NULL,
    guild_id    INTEGER NOT NULL,
    ref_id      INTEGER NOT NULL,
    hp          INTEGER NOT NULL,
    region      INTEGER NOT NULL,
    x           REAL NOT NULL,
    y           REAL NOT NULL,
    z           REAL NOT NULL,
    heading     INTEGER NOT NULL
);
