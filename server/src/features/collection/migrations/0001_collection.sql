-- The talismans in the collection book of a character: the number of the theme and the
-- slot there, both from 1, as collectionbook_theme.txt and collectionbook_item.txt
-- have them.

CREATE TABLE collected_talismans (
    character_id INTEGER NOT NULL
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED,
    theme        INTEGER NOT NULL,
    slot         INTEGER NOT NULL CHECK (slot >= 1),
    PRIMARY KEY (character_id, theme, slot)
);
