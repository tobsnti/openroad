-- What became of the characters in their jobs. Lines are only added, and they outlive the
-- characters they name.
CREATE TABLE job_log (
    line         BIGINT      PRIMARY KEY,
    written_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- The original's number of the event [F OpenVSRO, e404152d5], and what more there is to it:
    -- 19 killed a foe of its job      the id of that character
    -- 90 rose a level                 the experience it got
    -- 91 came to another percent      the experience it got, or lost below 0
    -- 94 left its job                 the gold that its guild owed it
    -- 98 went off with goods          their stars
    event        SMALLINT    NOT NULL,
    more         BIGINT      NOT NULL,
    -- The character, and how far it was in its job then. What it earned is that of the week.
    character_id INTEGER     NOT NULL,
    job          SMALLINT    NOT NULL,
    alias        TEXT        NOT NULL,
    level        SMALLINT    NOT NULL,
    experience   BIGINT      NOT NULL,
    earned       BIGINT      NOT NULL
);
