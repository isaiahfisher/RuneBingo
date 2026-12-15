CREATE TABLE pvm_bingo.bingo_participants (
    id             BIGSERIAL PRIMARY KEY,
    discord_id     BIGINT,
    runescape_name TEXT NOT NULL,
    entry_paid     BOOLEAN NOT NULL DEFAULT FALSE,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE UNIQUE INDEX bingo_participants_runescape_name_key
    ON pvm_bingo.bingo_participants (LOWER(runescape_name));

CREATE UNIQUE INDEX bingo_participants_discord_id_key
    ON pvm_bingo.bingo_participants (discord_id)
    WHERE discord_id IS NOT NULL;
