ALTER TABLE pvm_bingo.tiles
    ADD COLUMN detail TEXT CHECK (detail IS NULL OR char_length(detail) BETWEEN 1 AND 100),
    ADD COLUMN art JSONB CHECK (art IS NULL OR jsonb_typeof(art) = 'array');

CREATE TABLE pvm_bingo.assets (
    id BIGSERIAL PRIMARY KEY,
    guild_id BIGINT NOT NULL,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    kind TEXT NOT NULL CHECK (kind IN ('image', 'font')),
    file_name TEXT NOT NULL UNIQUE,
    content_type TEXT NOT NULL,
    byte_size BIGINT NOT NULL CHECK (byte_size > 0),
    width INTEGER CHECK (width IS NULL OR width > 0),
    height INTEGER CHECK (height IS NULL OR height > 0),
    uploaded_by BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX assets_guild_kind_name_key ON pvm_bingo.assets (guild_id, kind, LOWER(name));
