ALTER TABLE pvm_bingo.bingo_participants
    ALTER COLUMN discord_id SET NOT NULL,
    ALTER COLUMN runescape_name DROP NOT NULL,
    ADD COLUMN bingo_id BIGINT NOT NULL;

DROP INDEX pvm_bingo.bingo_participants_discord_id_key;
DROP INDEX pvm_bingo.bingo_participants_runescape_name_key;

CREATE UNIQUE INDEX bingo_participants_bingo_discord_key
    ON pvm_bingo.bingo_participants (bingo_id, discord_id);

CREATE UNIQUE INDEX bingo_participants_bingo_runescape_name_key
    ON pvm_bingo.bingo_participants (bingo_id, LOWER(runescape_name))
    WHERE runescape_name IS NOT NULL;
