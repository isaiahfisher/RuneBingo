CREATE TABLE pvm_bingo.bingos (
    id        BIGSERIAL PRIMARY KEY,
    name      TEXT NOT NULL,
    guild_id  BIGINT NOT NULL,
    starts_at TIMESTAMPTZ NOT NULL,
    ends_at   TIMESTAMPTZ NOT NULL,
    CONSTRAINT bingos_name_check
        CHECK (name = BTRIM(name) AND CHAR_LENGTH(name) BETWEEN 1 AND 100),
    CONSTRAINT bingos_guild_id_check
        CHECK (guild_id > 0),
    CONSTRAINT bingos_time_order_check
        CHECK (ends_at > starts_at)
);

CREATE UNIQUE INDEX bingos_guild_name_key
    ON pvm_bingo.bingos (guild_id, LOWER(name));
