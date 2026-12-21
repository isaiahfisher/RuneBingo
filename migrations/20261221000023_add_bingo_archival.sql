ALTER TABLE pvm_bingo.bingos
    ADD COLUMN archived_at TIMESTAMPTZ,
    ADD COLUMN archived_by BIGINT,
    ADD CONSTRAINT bingos_archived_check CHECK (
        (archived_at IS NULL AND archived_by IS NULL)
        OR (archived_at IS NOT NULL AND archived_by > 0)
    );

DROP INDEX pvm_bingo.bingos_guild_name_key;

CREATE UNIQUE INDEX bingos_guild_name_key
    ON pvm_bingo.bingos (guild_id, LOWER(name))
    WHERE archived_at IS NULL;
