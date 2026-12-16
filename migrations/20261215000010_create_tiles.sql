CREATE TABLE pvm_bingo.tiles (
    id             BIGSERIAL PRIMARY KEY,
    bingo_id       BIGINT NOT NULL REFERENCES pvm_bingo.bingos (id) ON DELETE RESTRICT,
    row            INT NOT NULL,
    col            INT NOT NULL,
    item_set_id    BIGINT NOT NULL REFERENCES pvm_bingo.item_sets (id) ON DELETE RESTRICT,
    count_mode     TEXT NOT NULL,
    required_count INT NOT NULL,
    points         INT NOT NULL DEFAULT 1,
    label          TEXT,
    CONSTRAINT tiles_row_check CHECK (row >= 0),
    CONSTRAINT tiles_col_check CHECK (col >= 0),
    CONSTRAINT tiles_count_mode_check CHECK (count_mode IN ('total', 'distinct')),
    CONSTRAINT tiles_required_count_check CHECK (required_count > 0),
    CONSTRAINT tiles_points_check CHECK (points >= 0),
    CONSTRAINT tiles_label_check
        CHECK (label IS NULL OR (label = BTRIM(label) AND CHAR_LENGTH(label) BETWEEN 1 AND 100))
);

CREATE UNIQUE INDEX tiles_bingo_cell_key
    ON pvm_bingo.tiles (bingo_id, row, col);

CREATE INDEX tiles_item_set_id_idx
    ON pvm_bingo.tiles (item_set_id);
