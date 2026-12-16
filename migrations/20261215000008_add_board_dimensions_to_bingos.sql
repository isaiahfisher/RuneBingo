ALTER TABLE pvm_bingo.bingos
    ADD COLUMN board_rows    INT NOT NULL,
    ADD COLUMN board_columns INT NOT NULL,
    ADD CONSTRAINT bingos_board_rows_check CHECK (board_rows > 0),
    ADD CONSTRAINT bingos_board_columns_check CHECK (board_columns > 0);
