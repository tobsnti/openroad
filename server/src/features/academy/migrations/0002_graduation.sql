-- What an academy has of the apprentices that graduated from it.

ALTER TABLE academies
    ADD COLUMN graduates BIGINT NOT NULL DEFAULT 0 CHECK (graduates BETWEEN 0 AND 4294967295),
    -- The points for what they thought of it, added up. A bad opinion takes some away.
    ADD COLUMN rating    INTEGER NOT NULL DEFAULT 0;

ALTER TABLE academy_members
    ADD COLUMN honor_points BIGINT NOT NULL DEFAULT 0
        CHECK (honor_points BETWEEN 0 AND 4294967295);
