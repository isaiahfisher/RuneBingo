use crate::runescape::RunescapeClient;

/// What the RuneScape API says about a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameCheck {
    Found,
    NotFound,
    Unavailable,
}

/// Asks the RuneScape API whether a name is a player whose Event Log can be read.
///
/// Any failure other than a clean "not found" is reported as unavailable, so a network problem
/// is never mistaken for a wrong name.
pub async fn check_name(client: &RunescapeClient, name: &str) -> NameCheck {
    match client.player_events(name).await {
        Ok(Some(_)) => NameCheck::Found,
        Ok(None) => NameCheck::NotFound,
        Err(error) => {
            tracing::warn!(%error, name, "could not check a RuneScape name");
            NameCheck::Unavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{MockRunescape, runescape_server};

    #[tokio::test]
    async fn a_player_with_a_visible_event_log_is_found() {
        let server = runescape_server().await;
        server.player_found("Example").await;

        assert_eq!(
            check_name(&server.client(), "Example").await,
            NameCheck::Found
        );
    }

    #[tokio::test]
    async fn a_missing_or_hidden_player_is_not_found() {
        let server = runescape_server().await;
        server.player_missing("Nobody").await;

        assert_eq!(
            check_name(&server.client(), "Nobody").await,
            NameCheck::NotFound
        );
    }

    #[tokio::test]
    async fn a_server_error_is_unavailable_and_not_a_wrong_name() {
        let server: MockRunescape = runescape_server().await;
        server.api_down().await;

        assert_eq!(
            check_name(&server.client(), "Example").await,
            NameCheck::Unavailable
        );
    }
}
