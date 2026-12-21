ALTER TABLE pvm_bingo.bingo_rulesets
    DROP CONSTRAINT bingo_rulesets_kind_check,
    ADD CONSTRAINT bingo_rulesets_kind_check CHECK (
        kind IN (
            'row_bonus', 'column_bonus', 'blackout_bonus', 'drop_counted_only_once',
            'pets_only_on_pet_tiles',
            'payout_winner_take_all', 'payout_top_three', 'payout_lottery', 'payout_items'
        )
    );
