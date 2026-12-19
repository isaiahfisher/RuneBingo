CREATE TABLE pvm_bingo.themes (
    id BIGSERIAL PRIMARY KEY,
    guild_id BIGINT,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    settings JSONB NOT NULL CHECK (jsonb_typeof(settings) = 'object'),
    created_by BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX themes_owner_name_key ON pvm_bingo.themes (COALESCE(guild_id, 0), LOWER(name));

INSERT INTO pvm_bingo.themes (guild_id, name, settings) VALUES
    (NULL, 'classic', '{"base": "classic"}'),
    (NULL, 'parchment', '{"base": "parchment"}'),
    (NULL, 'panels', '{"base": "panels"}'),
    (NULL, 'pirate', '{"base": "pirate"}');

ALTER TABLE pvm_bingo.bingos
    ADD COLUMN theme_id BIGINT REFERENCES pvm_bingo.themes (id) ON DELETE SET NULL;
