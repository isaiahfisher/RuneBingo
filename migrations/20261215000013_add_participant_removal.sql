ALTER TABLE pvm_bingo.bingo_participants
    ADD COLUMN removed_at TIMESTAMPTZ,
    ADD COLUMN removed_by BIGINT,
    ADD CONSTRAINT bingo_participants_removed_pair_check
        CHECK ((removed_at IS NULL) = (removed_by IS NULL)),
    ADD CONSTRAINT bingo_participants_removed_by_check
        CHECK (removed_by IS NULL OR removed_by > 0);

DROP INDEX pvm_bingo.bingo_participants_bingo_runescape_name_key;

CREATE UNIQUE INDEX bingo_participants_bingo_runescape_name_key
    ON pvm_bingo.bingo_participants (bingo_id, LOWER(runescape_name))
    WHERE runescape_name IS NOT NULL AND removed_at IS NULL;
