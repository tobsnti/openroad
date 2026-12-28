-- The guild that holds each fortress, by its id in siegefortress.txt. One that nobody holds has
-- no row. The guilds are another module's, so their number stands here without a reference.

CREATE TABLE siege_holders (
    fortress_id INTEGER PRIMARY KEY,
    guild_id    INTEGER NOT NULL
);
