CREATE TABLE pvm_bingo.drop_claims (
    player_drop_id BIGINT PRIMARY KEY
        REFERENCES pvm_bingo.player_drops (id) ON DELETE CASCADE,
    tile_id        BIGINT NOT NULL
        REFERENCES pvm_bingo.tiles (id) ON DELETE CASCADE,
    claimed_by     BIGINT,
    claimed_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT drop_claims_claimed_by_check CHECK (claimed_by IS NULL OR claimed_by > 0)
);

CREATE INDEX drop_claims_tile_idx
    ON pvm_bingo.drop_claims (tile_id);
