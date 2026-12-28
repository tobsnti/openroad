-- What the trades of a week brought for a guild, until its members share it.
CREATE TABLE job_pots (
    -- That of its members: 2 thief, 3 hunter.
    job  INTEGER PRIMARY KEY CHECK (job BETWEEN 2 AND 3),
    -- The week, since 1970.
    week BIGINT  NOT NULL CHECK (week BETWEEN 0 AND 4294967295),
    gold BIGINT  NOT NULL CHECK (gold >= 0)
);
