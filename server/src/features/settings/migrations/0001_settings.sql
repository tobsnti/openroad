-- What the client of a character leaves with the server: a mark, the words of its
-- automatic potions and what lies on its quickslots.

CREATE TABLE client_settings (
    character_id   INTEGER  PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    mark           SMALLINT NOT NULL,
    auto_hp        INTEGER  NOT NULL,
    auto_mp        INTEGER  NOT NULL,
    auto_universal INTEGER  NOT NULL,
    auto_delay     SMALLINT NOT NULL
);

CREATE TABLE quickslots (
    character_id INTEGER  NOT NULL
        REFERENCES client_settings DEFERRABLE INITIALLY DEFERRED,
    slot         SMALLINT NOT NULL,
    kind         SMALLINT NOT NULL,
    data         BIGINT   NOT NULL,
    PRIMARY KEY (character_id, slot)
);
