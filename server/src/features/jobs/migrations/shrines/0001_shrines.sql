-- How the job guilds stand in their war for the shrines of Egypt.
CREATE TABLE shrines (
    -- 0 Anubis and Isis, 1 Haroeris and Seth, 2 Selkis and Neith.
    shrine              INTEGER PRIMARY KEY CHECK (shrine BETWEEN 0 AND 2),
    -- When it opened last, in seconds since 1970.
    opened              BIGINT  NOT NULL CHECK (opened >= 0),
    -- Whom it is open for: 0 nobody, 1 the traders and the hunters, 2 the thieves, 3 all.
    side                INTEGER NOT NULL CHECK (side BETWEEN 0 AND 3),
    -- What both sides earned since then.
    traders_and_hunters BIGINT  NOT NULL CHECK (traders_and_hunters BETWEEN 0 AND 4294967295),
    thieves             BIGINT  NOT NULL CHECK (thieves BETWEEN 0 AND 4294967295)
);
