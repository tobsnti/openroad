-- The guilds that applied for the next war, each for one fortress, by its id in
-- siegefortress.txt: to attack it (side 0) or to defend it (1). The guilds are another module's,
-- so their number stands here without a reference.

CREATE TABLE siege_applications (
    guild_id    INTEGER PRIMARY KEY,
    fortress_id INTEGER NOT NULL,
    side        SMALLINT NOT NULL
);
