ALTER TABLE pvm_bingo.bingo_participants
    ADD CONSTRAINT bingo_participants_bingo_id_fkey
        FOREIGN KEY (bingo_id) REFERENCES pvm_bingo.bingos (id) ON DELETE RESTRICT;
