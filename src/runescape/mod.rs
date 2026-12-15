pub mod events;

use anyhow::{Context, Result};

/// The `User-Agent` sent with every RuneScape Platform API request.
///
/// Jagex asks API consumers to identify their application and a way to contact the
/// author. The version is read from `Cargo.toml` at compile time, so it never drifts.
const USER_AGENT: &str = concat!(
    "RuneBingo/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/isaiahfisher/RuneBingo; Discord @Cou90)"
);

/// Thin wrapper around a `reqwest::Client` for calling the RS3 Platform API.
///
/// The inner client is built here with the project's `User-Agent` already set, so every
/// request made through this type identifies the bot without callers having to remember.
/// Endpoints will be added as the bingo features need them.
#[derive(Clone)]
pub struct RunescapeClient {
    #[allow(dead_code)]
    http: reqwest::Client,
}

impl RunescapeClient {
    /// Builds a client that sends [`USER_AGENT`] on every request.
    ///
    /// # Errors
    /// Returns an error if the underlying HTTP client cannot be constructed, for example
    /// if the TLS backend fails to initialise.
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .build()
            .context("failed to build the RuneScape HTTP client")?;

        Ok(Self { http })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_names_the_project_version_and_contact() {
        assert!(USER_AGENT.starts_with(&format!("RuneBingo/{}", env!("CARGO_PKG_VERSION"))));
        assert!(USER_AGENT.contains("https://github.com/isaiahfisher/RuneBingo"));
        assert!(USER_AGENT.contains("@Cou90"));
    }

    #[test]
    fn user_agent_is_a_valid_header_value() {
        assert!(reqwest::header::HeaderValue::from_str(USER_AGENT).is_ok());
    }

    #[test]
    fn client_builds_successfully() {
        assert!(RunescapeClient::new().is_ok());
    }
}
