CREATE TABLE pvm_bingo.relink_requests (
    id             BIGSERIAL PRIMARY KEY,
    participant_id BIGINT      NOT NULL REFERENCES pvm_bingo.bingo_participants (id) ON DELETE RESTRICT,
    requested_name TEXT        NOT NULL,
    previous_name  TEXT,
    status         TEXT        NOT NULL DEFAULT 'pending',
    requested_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    decided_by     BIGINT,
    decided_at     TIMESTAMPTZ,
    CONSTRAINT relink_requests_status_check
        CHECK (status IN ('pending', 'approved', 'denied')),
    CONSTRAINT relink_requests_decision_check
        CHECK ((status = 'pending') = (decided_at IS NULL) AND (decided_at IS NULL) = (decided_by IS NULL)),
    CONSTRAINT relink_requests_decided_by_check
        CHECK (decided_by IS NULL OR decided_by > 0)
);

CREATE UNIQUE INDEX relink_requests_one_pending_key
    ON pvm_bingo.relink_requests (participant_id) WHERE status = 'pending';
