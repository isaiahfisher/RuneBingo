CREATE TABLE pvm_bingo.teams (
    id         BIGSERIAL PRIMARY KEY,
    bingo_id   BIGINT NOT NULL REFERENCES pvm_bingo.bingos (id) ON DELETE RESTRICT,
    name       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT teams_name_check
        CHECK (name = BTRIM(name) AND CHAR_LENGTH(name) BETWEEN 1 AND 100)
);

CREATE UNIQUE INDEX teams_bingo_name_key
    ON pvm_bingo.teams (bingo_id, LOWER(name));

CREATE UNIQUE INDEX teams_id_bingo_key
    ON pvm_bingo.teams (id, bingo_id);

ALTER TABLE pvm_bingo.bingo_participants
    ADD COLUMN team_id BIGINT,
    ADD CONSTRAINT bingo_participants_team_fkey
        FOREIGN KEY (team_id, bingo_id) REFERENCES pvm_bingo.teams (id, bingo_id) ON DELETE RESTRICT;
