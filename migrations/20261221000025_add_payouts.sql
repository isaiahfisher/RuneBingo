ALTER TABLE pvm_bingo.bingo_rulesets
    DROP CONSTRAINT bingo_rulesets_kind_check,
    ADD CONSTRAINT bingo_rulesets_kind_check CHECK (
        kind IN (
            'row_bonus', 'column_bonus', 'blackout_bonus', 'drop_counted_only_once',
            'payout_winner_take_all', 'payout_top_three', 'payout_lottery', 'payout_items'
        )
    );

CREATE UNIQUE INDEX bingo_rulesets_one_payout_key
    ON pvm_bingo.bingo_rulesets (bingo_id)
    WHERE kind LIKE 'payout\_%';

CREATE TABLE pvm_bingo.special_payouts (
    bingo_id   BIGINT NOT NULL REFERENCES pvm_bingo.bingos (id) ON DELETE RESTRICT,
    place      INTEGER NOT NULL,
    prize      TEXT NOT NULL,
    per_player BOOLEAN NOT NULL DEFAULT TRUE,
    created_by BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (bingo_id, place),
    CONSTRAINT special_payouts_place_check CHECK (place BETWEEN 1 AND 25),
    CONSTRAINT special_payouts_prize_check
        CHECK (prize = BTRIM(prize) AND CHAR_LENGTH(prize) BETWEEN 1 AND 200),
    CONSTRAINT special_payouts_created_by_check CHECK (created_by > 0)
);

ALTER TABLE pvm_bingo.bingos
    ADD COLUMN lottery_drawn_at TIMESTAMPTZ,
    ADD COLUMN lottery_drawn_by BIGINT,
    ADD COLUMN lottery_winners BIGINT[],
    ADD CONSTRAINT bingos_lottery_check CHECK (
        (lottery_drawn_at IS NULL AND lottery_drawn_by IS NULL AND lottery_winners IS NULL)
        OR (lottery_drawn_at IS NOT NULL AND lottery_drawn_by > 0 AND lottery_winners IS NOT NULL)
    );
