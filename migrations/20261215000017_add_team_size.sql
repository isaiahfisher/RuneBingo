ALTER TABLE pvm_bingo.bingos
    ADD COLUMN team_size INTEGER,
    ADD CONSTRAINT bingos_team_size_check CHECK (team_size IS NULL OR team_size >= 1);
