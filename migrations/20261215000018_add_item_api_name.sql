ALTER TABLE pvm_bingo.items
    ADD COLUMN api_name TEXT,
    ADD CONSTRAINT items_api_name_check
        CHECK (api_name IS NULL OR (api_name = BTRIM(api_name) AND api_name <> ''));

CREATE INDEX items_api_name_idx
    ON pvm_bingo.items (LOWER(api_name));
