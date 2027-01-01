-- Which marks a character has: 1 the sprout of a beginner, 2 the mark of a helper, 3 both.
ALTER TABLE beginner_marks
    ADD COLUMN name_flags SMALLINT NOT NULL DEFAULT 1 CHECK (name_flags BETWEEN 1 AND 3);
ALTER TABLE beginner_marks ALTER COLUMN name_flags DROP DEFAULT;
