-- What stands at the places of the fortresses, by the ids in eventzonedata.txt. A place without a
-- row has what that table names for it. guild_id is the guild whose players have built it, 0 for
-- what the fortress has itself, and built_at is in seconds since 1970.

CREATE TABLE siege_structures (
    place_id INTEGER PRIMARY KEY,
    ref_id   INTEGER NOT NULL,
    guild_id INTEGER NOT NULL,
    hp       INTEGER NOT NULL,
    state    SMALLINT NOT NULL,
    built_at BIGINT NOT NULL
);
