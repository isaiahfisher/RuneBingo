ALTER TABLE pvm_bingo.player_drops
    ADD COLUMN added_by BIGINT,
    ADD COLUMN removed_at TIMESTAMPTZ,
    ADD COLUMN removed_by BIGINT,
    ADD CONSTRAINT player_drops_added_by_check CHECK (added_by IS NULL OR added_by > 0),
    ADD CONSTRAINT player_drops_removed_check CHECK (
        (removed_at IS NULL AND removed_by IS NULL)
        OR (removed_at IS NOT NULL AND removed_by > 0)
    );
