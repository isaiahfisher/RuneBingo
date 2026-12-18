pub mod events;
pub mod names;
pub mod verification;

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use reqwest::{StatusCode, Url};
use serde::Deserialize;

use crate::runescape::events::PlayerEventsResponse;

/// The `User-Agent` sent with every RuneScape Platform API request.
///
/// Jagex asks API consumers to identify their application and a way to contact the
/// author. The version is read from `Cargo.toml` at compile time, so it never drifts.
const USER_AGENT: &str = concat!(
    "RuneBingo/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/isaiahfisher/RuneBingo; Discord @Cou90)"
);

/// Base URL of the Adventurer's Log module of the RuneScape Platform API.
const DEFAULT_BASE_URL: &str = "https://secure.runescape.com/m=adventurers-log/api/v1";

/// How long to wait for the API before giving up on a request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// The error code the Adventurer's Log returns for a player that does not exist or whose
/// activity is hidden from public view.
const PLAYER_NOT_FOUND: &str = "PLAYER_NOT_FOUND";

/// How many characters of an unexpected response body to include in an error message.
const ERROR_BODY_PREVIEW_CHARS: usize = 200;

/// The API refused a request with HTTP 429 because too many were sent.
///
/// `retry_after` is the wait the API asked for in its `Retry-After` header, when it gave one in
/// seconds. Callers find this inside the returned error with `downcast_ref`, so they can back off
/// instead of treating it like any other failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    pub retry_after: Option<Duration>,
}

impl std::fmt::Display for RateLimited {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.retry_after {
            Some(wait) => write!(
                formatter,
                "the API returned 429 Too Many Requests and asked to wait {}s",
                wait.as_secs()
            ),
            None => write!(formatter, "the API returned 429 Too Many Requests"),
        }
    }
}

impl std::error::Error for RateLimited {}

/// Reads a `Retry-After` header given in whole seconds. The HTTP-date form is ignored.
fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
        .map(Duration::from_secs)
}

/// The JSON body Adventurer's Log endpoints return on failure, such as
/// `{"error":"PLAYER_NOT_FOUND"}`.
#[derive(Deserialize)]
struct ApiError {
    error: String,
}

/// Thin wrapper around a `reqwest::Client` for calling the RS3 Platform API.
///
/// The inner client is built here with the project's `User-Agent` already set, so every
/// request made through this type identifies the bot without callers having to remember.
/// Endpoints will be added as the bingo features need them.
#[derive(Clone)]
pub struct RunescapeClient {
    http: reqwest::Client,
    base_url: String,
}

impl RunescapeClient {
    /// Builds a client that sends [`USER_AGENT`] on every request and talks to the real API.
    ///
    /// # Errors
    /// Returns an error if the underlying HTTP client cannot be constructed, for example
    /// if the TLS backend fails to initialise.
    pub fn new() -> Result<Self> {
        Self::with_base_url(DEFAULT_BASE_URL)
    }

    /// Builds a client against another base URL, which lets tests point it at a local server.
    pub(crate) fn with_base_url(base_url: &str) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .context("failed to build the RuneScape HTTP client")?;

        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
        })
    }

    /// Fetches the 20 most recent Adventurer's Log events for a player.
    ///
    /// Returns `Ok(None)` when the API reports `PLAYER_NOT_FOUND`, which covers both a name
    /// that does not exist and a player whose activity is hidden from public view. That is an
    /// expected outcome, so it is not an error. Responses are cached by Jagex for up to ten
    /// minutes, so polling faster than that returns the same data.
    ///
    /// The name is placed in the URL path with percent-encoding, so spaces and characters
    /// such as `/` or `?` cannot alter the request path.
    ///
    /// # Errors
    /// Returns an error if the name is empty, the request fails or times out, the API answers
    /// with any other failure status, a 404 whose body is not `PLAYER_NOT_FOUND`, or the body
    /// cannot be decoded. Throttling (HTTP 429) is an error that carries a [`RateLimited`].
    pub async fn player_events(&self, name: &str) -> Result<Option<PlayerEventsResponse>> {
        let url = self.player_events_url(name)?;

        let response = self
            .http
            .get(url)
            .send()
            .await
            .with_context(|| format!("request for the events of {name:?} failed"))?;
        let status = response.status();

        if status == StatusCode::TOO_MANY_REQUESTS {
            let limited = RateLimited {
                retry_after: retry_after(response.headers()),
            };
            return Err(anyhow::Error::new(limited).context(format!(
                "Player Events API refused the request for {name:?}"
            )));
        }

        if status.is_success() {
            return response
                .json::<PlayerEventsResponse>()
                .await
                .with_context(|| format!("could not decode the events response for {name:?}"))
                .map(Some);
        }

        let body = response.text().await.unwrap_or_default();
        if status == StatusCode::NOT_FOUND && is_player_not_found(&body) {
            return Ok(None);
        }

        bail!(
            "Player Events API returned {status} for {name:?}: {}",
            preview(&body)
        )
    }

    /// Builds the Player Events URL for a name, percent-encoding it as a single path segment.
    fn player_events_url(&self, name: &str) -> Result<Url> {
        let name = name.trim();
        if name.is_empty() {
            bail!("player name is empty");
        }

        let mut url = Url::parse(&self.base_url).context("invalid RuneScape API base URL")?;
        url.path_segments_mut()
            .map_err(|()| anyhow!("RuneScape API base URL cannot have path segments"))?
            .pop_if_empty()
            .push("playerEvents")
            .push(name);

        Ok(url)
    }
}

/// Whether a response body is the API's `PLAYER_NOT_FOUND` error. Anything that is not that
/// JSON, such as an HTML error page, is deliberately not treated as a missing player.
fn is_player_not_found(body: &str) -> bool {
    serde_json::from_str::<ApiError>(body)
        .map(|api_error| api_error.error == PLAYER_NOT_FOUND)
        .unwrap_or(false)
}

/// The first part of a response body, for error messages.
fn preview(body: &str) -> String {
    body.chars().take(ERROR_BODY_PREVIEW_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const API_PATH: &str = "/m=adventurers-log/api/v1";

    const EVENTS_JSON: &str = r#"{
        "name": "Example",
        "events": [
            {"date":"2026-12-02T13:36:38Z","details":"After killing a Raksha, it dropped a pair of fleeting boots.","text":"I found a pair of fleeting boots","type":"rs_plog_item_drop"},
            {"date":"2026-12-02T13:36:38Z","details":"I killed 13 Rakshas.","text":"I killed 13 Rakshas.","type":"rs_plog_npc_kill_count"}
        ]
    }"#;

    async fn client_for(server: &MockServer) -> RunescapeClient {
        RunescapeClient::with_base_url(&format!("{}{API_PATH}", server.uri())).unwrap()
    }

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

    #[test]
    fn the_url_encodes_spaces_in_a_name() {
        let client = RunescapeClient::new().unwrap();

        assert_eq!(
            client.player_events_url("Test Player").unwrap().as_str(),
            "https://secure.runescape.com/m=adventurers-log/api/v1/playerEvents/Test%20Player"
        );
    }

    #[test]
    fn the_url_cannot_be_altered_by_special_characters_in_a_name() {
        let client = RunescapeClient::new().unwrap();
        let url = client.player_events_url("a/b?c#d").unwrap();

        assert_eq!(
            url.path_segments().unwrap().next_back(),
            Some("a%2Fb%3Fc%23d")
        );
        assert_eq!(url.query(), None);
        assert_eq!(url.fragment(), None);
    }

    #[test]
    fn a_trailing_slash_on_the_base_url_is_ignored() {
        let client = RunescapeClient::with_base_url("http://localhost:1/api/").unwrap();

        assert_eq!(
            client.player_events_url("Example").unwrap().as_str(),
            "http://localhost:1/api/playerEvents/Example"
        );
    }

    #[test]
    fn an_empty_name_is_rejected_before_any_request() {
        let client = RunescapeClient::new().unwrap();

        assert!(client.player_events_url("").is_err());
        assert!(client.player_events_url("   ").is_err());
    }

    #[tokio::test]
    async fn fetches_and_decodes_events_sending_our_user_agent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("{API_PATH}/playerEvents/Example")))
            .and(header("user-agent", USER_AGENT))
            .respond_with(ResponseTemplate::new(200).set_body_raw(EVENTS_JSON, "application/json"))
            .expect(1)
            .mount(&server)
            .await;

        let response = client_for(&server)
            .await
            .player_events("Example")
            .await
            .unwrap()
            .unwrap();

        assert_eq!(response.events.len(), 2);
        assert!(response.events[0].as_drop().is_some());
    }

    #[tokio::test]
    async fn requests_a_name_with_a_space_percent_encoded() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("{API_PATH}/playerEvents/Test%20Player")))
            .respond_with(ResponseTemplate::new(200).set_body_raw(EVENTS_JSON, "application/json"))
            .expect(1)
            .mount(&server)
            .await;

        let response = client_for(&server).await.player_events("Test Player").await;

        assert!(response.unwrap().is_some());
    }

    #[tokio::test]
    async fn player_not_found_is_none_not_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_raw(r#"{"error":"PLAYER_NOT_FOUND"}"#, "application/json"),
            )
            .mount(&server)
            .await;

        let response = client_for(&server).await.player_events("Nobody").await;

        assert!(response.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_404_that_is_not_player_not_found_is_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404).set_body_string("<html>Not Found</html>"))
            .mount(&server)
            .await;

        let error = client_for(&server)
            .await
            .player_events("Example")
            .await
            .unwrap_err();

        assert!(error.to_string().contains("404"));
        assert!(error.to_string().contains("<html>Not Found</html>"));
    }

    #[tokio::test]
    async fn a_server_error_is_an_error_with_the_status() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(500)
                    .set_body_raw(r#"{"error":"INTERNAL_ERROR"}"#, "application/json"),
            )
            .mount(&server)
            .await;

        let error = client_for(&server)
            .await
            .player_events("Example")
            .await
            .unwrap_err();

        assert!(error.to_string().contains("500"));
        assert!(error.to_string().contains("INTERNAL_ERROR"));
    }

    #[tokio::test]
    async fn throttling_is_an_error_with_the_status() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;

        let error = client_for(&server)
            .await
            .player_events("Example")
            .await
            .unwrap_err();

        assert!(format!("{error:#}").contains("429"));
        assert_eq!(
            error.downcast_ref::<RateLimited>(),
            Some(&RateLimited { retry_after: None })
        );
    }

    #[tokio::test]
    async fn throttling_carries_the_retry_after_wait() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "45"))
            .mount(&server)
            .await;

        let error = client_for(&server)
            .await
            .player_events("Example")
            .await
            .unwrap_err();

        assert_eq!(
            error.downcast_ref::<RateLimited>(),
            Some(&RateLimited {
                retry_after: Some(Duration::from_secs(45))
            })
        );
    }

    #[test]
    fn a_retry_after_date_or_junk_is_ignored() {
        let mut headers = reqwest::header::HeaderMap::new();
        assert_eq!(retry_after(&headers), None);
        headers.insert(
            reqwest::header::RETRY_AFTER,
            "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(retry_after(&headers), None);
        headers.insert(reqwest::header::RETRY_AFTER, " 12 ".parse().unwrap());
        assert_eq!(retry_after(&headers), Some(Duration::from_secs(12)));
    }

    #[tokio::test]
    async fn an_undecodable_success_body_is_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;

        let response = client_for(&server).await.player_events("Example").await;

        assert!(response.is_err());
    }

    #[tokio::test]
    async fn an_empty_name_makes_no_request() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;

        let response = client_for(&server).await.player_events("  ").await;

        assert!(response.is_err());
    }

    #[tokio::test]
    async fn an_unreachable_server_is_an_error() {
        let client = RunescapeClient::with_base_url("http://127.0.0.1:1/api").unwrap();

        assert!(client.player_events("Example").await.is_err());
    }

    #[test]
    fn only_the_player_not_found_body_counts_as_a_missing_player() {
        assert!(is_player_not_found(r#"{"error":"PLAYER_NOT_FOUND"}"#));
        assert!(!is_player_not_found(r#"{"error":"INTERNAL_ERROR"}"#));
        assert!(!is_player_not_found("<html>PLAYER_NOT_FOUND</html>"));
        assert!(!is_player_not_found(""));
    }
}
