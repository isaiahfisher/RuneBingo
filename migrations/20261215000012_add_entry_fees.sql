ALTER TABLE pvm_bingo.bingos
    ADD COLUMN member_fee BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN guest_fee  BIGINT NOT NULL DEFAULT 0,
    ADD CONSTRAINT bingos_member_fee_check CHECK (member_fee >= 0),
    ADD CONSTRAINT bingos_guest_fee_check CHECK (guest_fee >= 0);

ALTER TABLE pvm_bingo.bingo_participants
    DROP COLUMN entry_paid,
    ADD COLUMN is_clan_member BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN paid_at        TIMESTAMPTZ,
    ADD COLUMN paid_by        BIGINT,
    ADD CONSTRAINT bingo_participants_paid_pair_check
        CHECK ((paid_at IS NULL) = (paid_by IS NULL)),
    ADD CONSTRAINT bingo_participants_paid_by_check
        CHECK (paid_by IS NULL OR paid_by > 0);
