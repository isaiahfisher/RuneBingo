CREATE TABLE pvm_bingo.items (
    id   BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL
);

CREATE UNIQUE INDEX items_name_key
    ON pvm_bingo.items (LOWER(name));

CREATE TABLE pvm_bingo.player_drops (
    id             BIGSERIAL PRIMARY KEY,
    participant_id BIGINT NOT NULL
        REFERENCES pvm_bingo.bingo_participants (id) ON DELETE CASCADE,
    item_id        BIGINT NOT NULL
        REFERENCES pvm_bingo.items (id) ON DELETE RESTRICT,
    occurred_at    TIMESTAMPTZ NOT NULL,
    recorded_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE UNIQUE INDEX player_drops_participant_item_time_key
    ON pvm_bingo.player_drops (participant_id, item_id, occurred_at);

CREATE INDEX player_drops_participant_time_idx
    ON pvm_bingo.player_drops (participant_id, occurred_at);

CREATE INDEX player_drops_item_idx
    ON pvm_bingo.player_drops (item_id);
