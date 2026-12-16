/// Where a bingo is in time relative to a given moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Upcoming,
    Ended,
}

impl Status {
    /// The sort rank used when listing: running bingos first, then upcoming, then ended.
    pub(crate) fn rank(self) -> i32 {
        match self {
            Status::Running => 0,
            Status::Upcoming => 1,
            Status::Ended => 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_ranks_before_upcoming_before_ended() {
        assert!(Status::Running.rank() < Status::Upcoming.rank());
        assert!(Status::Upcoming.rank() < Status::Ended.rank());
    }
}
