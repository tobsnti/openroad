-- The nickname the master gave a member.

ALTER TABLE guild_members
    ADD COLUMN nickname TEXT NOT NULL DEFAULT '';
