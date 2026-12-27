-- The guild that an item or gold went to or came from; nobody else is on the
-- other side then, so other_id is 0. Without a guild this is 0.
ALTER TABLE item_log
    ADD COLUMN guild_id INTEGER NOT NULL DEFAULT 0;
