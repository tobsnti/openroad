-- The characters whose players want the sprout of a beginner by their name.

CREATE TABLE beginner_marks (
    character_id INTEGER PRIMARY KEY
        REFERENCES characters DEFERRABLE INITIALLY DEFERRED
);
