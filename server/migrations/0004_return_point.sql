-- The gate building a character returns to, by its ref, as the original keeps
-- it (0x7059, studio decision 0028). The characters stored before return to
-- Jangan's gate, the server's first return point (teleport::FIRST_RETURN_POINT).
ALTER TABLE characters ADD COLUMN return_point BIGINT NOT NULL DEFAULT 2094
    CHECK (return_point BETWEEN 0 AND 4294967295);
