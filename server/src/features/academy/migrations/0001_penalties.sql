-- From when on a character may found an academy again, ask others into its own
-- and join one, in seconds since 1970-01-01 UTC, 0 where it never had to wait.

CREATE TABLE academy_penalties (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    founds       BIGINT NOT NULL CHECK (founds >= 0),
    invites      BIGINT NOT NULL CHECK (invites >= 0),
    joins        BIGINT NOT NULL CHECK (joins >= 0)
);
