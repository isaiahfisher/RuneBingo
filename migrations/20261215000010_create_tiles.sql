CREATE TABLE pvm_bingo.tiles (
    id             BIGSERIAL PRIMARY KEY,
    bingo_id       BIGINT NOT NULL REFERENCES pvm_bingo.bingos (id) ON DELETE RESTRICT,
    row            INT NOT NULL,
    col            INT NOT NULL,
    item_id        BIGINT REFERENCES pvm_bingo.items (id) ON DELETE RESTRICT,
    item_set_id    BIGINT REFERENCES pvm_bingo.item_sets (id) ON DELETE RESTRICT,
    count_mode     TEXT NOT NULL,
    required_count INT NOT NULL,
    points         INT NOT NULL DEFAULT 1,
    label          TEXT,
    CONSTRAINT tiles_row_check CHECK (row >= 0),
    CONSTRAINT tiles_col_check CHECK (col >= 0),
    CONSTRAINT tiles_target_check
        CHECK ((item_id IS NOT NULL) <> (item_set_id IS NOT NULL)),
    CONSTRAINT tiles_count_mode_check CHECK (count_mode IN ('total', 'distinct')),
    CONSTRAINT tiles_single_item_total_check
        CHECK (item_id IS NULL OR count_mode = 'total'),
    CONSTRAINT tiles_required_count_check CHECK (required_count > 0),
    CONSTRAINT tiles_points_check CHECK (points >= 0),
    CONSTRAINT tiles_label_check
        CHECK (label IS NULL OR (label = BTRIM(label) AND CHAR_LENGTH(label) BETWEEN 1 AND 100))
);

CREATE UNIQUE INDEX tiles_bingo_cell_key
    ON pvm_bingo.tiles (bingo_id, row, col);

CREATE INDEX tiles_item_id_idx
    ON pvm_bingo.tiles (item_id);

CREATE INDEX tiles_item_set_id_idx
    ON pvm_bingo.tiles (item_set_id);

CREATE VIEW pvm_bingo.tile_items AS
    SELECT t.id AS tile_id, t.item_id
    FROM pvm_bingo.tiles t
    WHERE t.item_id IS NOT NULL
    UNION ALL
    SELECT t.id AS tile_id, si.item_id
    FROM pvm_bingo.tiles t
    JOIN pvm_bingo.item_set_items si ON si.item_set_id = t.item_set_id;
