CREATE TABLE pvm_bingo.bingo_rulesets (
    bingo_id   BIGINT NOT NULL REFERENCES pvm_bingo.bingos (id) ON DELETE RESTRICT,
    kind       TEXT NOT NULL,
    settings   JSONB NOT NULL DEFAULT '{}'::JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_by BIGINT NOT NULL,
    PRIMARY KEY (bingo_id, kind),
    CONSTRAINT bingo_rulesets_kind_check CHECK (
        kind IN ('row_bonus', 'column_bonus', 'blackout_bonus', 'drop_counted_only_once')
    ),
    CONSTRAINT bingo_rulesets_settings_check CHECK (JSONB_TYPEOF(settings) = 'object'),
    CONSTRAINT bingo_rulesets_created_by_check CHECK (created_by > 0)
);
