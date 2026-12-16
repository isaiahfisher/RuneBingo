CREATE TABLE pvm_bingo.item_sets (
    id         BIGSERIAL PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT item_sets_name_check
        CHECK (name = BTRIM(name) AND CHAR_LENGTH(name) BETWEEN 1 AND 100)
);

CREATE UNIQUE INDEX item_sets_name_key
    ON pvm_bingo.item_sets (LOWER(name));

CREATE TABLE pvm_bingo.item_set_items (
    item_set_id BIGINT NOT NULL REFERENCES pvm_bingo.item_sets (id) ON DELETE CASCADE,
    item_id     BIGINT NOT NULL REFERENCES pvm_bingo.items (id) ON DELETE RESTRICT,
    PRIMARY KEY (item_set_id, item_id)
);

CREATE INDEX item_set_items_item_id_idx
    ON pvm_bingo.item_set_items (item_id);
