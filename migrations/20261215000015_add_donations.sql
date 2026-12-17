CREATE TABLE pvm_bingo.donations (
    id               BIGSERIAL PRIMARY KEY,
    bingo_id         BIGINT      NOT NULL REFERENCES pvm_bingo.bingos (id) ON DELETE RESTRICT,
    donor_discord_id BIGINT,
    amount           BIGINT      NOT NULL,
    recorded_by      BIGINT      NOT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT donations_amount_check CHECK (amount > 0),
    CONSTRAINT donations_recorded_by_check CHECK (recorded_by > 0),
    CONSTRAINT donations_donor_check CHECK (donor_discord_id IS NULL OR donor_discord_id > 0)
);

CREATE INDEX donations_bingo_id_idx ON pvm_bingo.donations (bingo_id, id DESC);
