ALTER TABLE pvm_bingo.items
    ADD COLUMN emoji_id BIGINT,
    ADD CONSTRAINT items_emoji_id_check
        CHECK (emoji_id IS NULL OR emoji_id > 0);
