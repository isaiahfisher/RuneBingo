/// How a tile counts the drops that match it.
///
/// `Total` adds up every matching drop. `Distinct` counts each different item of an item set once,
/// so ten copies of one item still count as one. A tile on a single item is always `Total`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountMode {
    Total,
    Distinct,
}

impl CountMode {
    /// The value stored in the `count_mode` column.
    pub fn as_str(self) -> &'static str {
        match self {
            CountMode::Total => "total",
            CountMode::Distinct => "distinct",
        }
    }

    /// Reads the stored column value, or `None` if it is not a known mode.
    pub fn from_db(value: &str) -> Option<CountMode> {
        match value {
            "total" => Some(CountMode::Total),
            "distinct" => Some(CountMode::Distinct),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_value_round_trips() {
        for mode in [CountMode::Total, CountMode::Distinct] {
            assert_eq!(CountMode::from_db(mode.as_str()), Some(mode));
        }
    }

    #[test]
    fn an_unknown_stored_value_is_rejected() {
        assert_eq!(CountMode::from_db("sum"), None);
    }
}
