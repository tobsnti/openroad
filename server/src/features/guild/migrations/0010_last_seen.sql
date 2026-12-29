-- When a member came into the game last or left it: a guild whose master stays away can elect
-- another. Who is in a guild by now was not away yet.

ALTER TABLE guild_members
    ADD COLUMN last_seen BIGINT NOT NULL DEFAULT extract(epoch FROM now())::BIGINT
        CHECK (last_seen >= 0);
ALTER TABLE guild_members ALTER COLUMN last_seen DROP DEFAULT;
