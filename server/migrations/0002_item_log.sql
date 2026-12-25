-- What passed from one character to another, written in the change set that moved
-- it: a line for who gave and one for who got. Lines are only added, and they
-- outlive the characters and the items they name.
CREATE TABLE item_log (
    change_set   BIGINT NOT NULL,
    line         INTEGER NOT NULL,
    written_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- The original's number of the deed: in a trade 57 and 58 for an item given
    -- and taken, 59 and 60 for gold [F OpenVSRO, 3fd41c714].
    operation    SMALLINT NOT NULL CHECK (operation BETWEEN 0 AND 255),
    -- Whose line it is, and the other one.
    character_id INTEGER NOT NULL,
    other_id     INTEGER NOT NULL,
    -- The item and how many of it. For gold serial and ref are 0.
    serial       BIGINT NOT NULL CHECK (serial >= 0),
    ref_id       BIGINT NOT NULL CHECK (ref_id BETWEEN 0 AND 4294967295),
    amount       BIGINT NOT NULL CHECK (amount > 0),
    PRIMARY KEY (change_set, line)
);
