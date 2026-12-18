pub mod import;
pub mod parse;

use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde::Deserialize;

use crate::wiki::parse::Section;

/// The `User-Agent` sent to the RuneScape Wiki, which asks API clients to identify themselves.
const USER_AGENT: &str = concat!(
    "RuneBingo/",
    env!("CARGO_PKG_VERSION"),
    " wiki item importer"
);

/// The MediaWiki API endpoint of the RuneScape Wiki.
const WIKI_API_URL: &str = "https://runescape.wiki/api.php";

/// How long to wait for the wiki before giving up on a request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// The pause before every request, so a full import stays well inside the wiki's rate limits.
const REQUEST_GAP: Duration = Duration::from_millis(300);

/// The body of a `parse` request, or the error the API returns instead.
#[derive(Deserialize)]
struct ParseResponse {
    parse: Option<ParseBody>,
    error: Option<ApiError>,
}

/// The parts of a `parse` result this importer asks for; each is present only when requested.
#[derive(Deserialize)]
struct ParseBody {
    sections: Option<Vec<Section>>,
    wikitext: Option<String>,
}

/// A MediaWiki API error, such as `missingtitle` for a page that does not exist.
#[derive(Deserialize)]
struct ApiError {
    code: String,
    info: String,
}

/// Reads page structure and wikitext from the RuneScape Wiki's MediaWiki API.
///
/// Only the API is used, never rendered HTML. Redirects are followed, so a renamed page still
/// resolves. Requests are made one at a time with a fixed pause between them.
pub struct WikiClient {
    http: reqwest::Client,
}

impl WikiClient {
    /// Builds a client that identifies itself with [`USER_AGENT`].
    ///
    /// # Errors
    /// Returns an error if the HTTP client cannot be constructed.
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .context("failed to build the wiki HTTP client")?;
        Ok(Self { http })
    }

    /// Lists the headings of a page in order, with the index each is fetched by.
    ///
    /// # Errors
    /// Returns an error if the page does not exist or the request fails.
    pub async fn sections(&self, page: &str) -> Result<Vec<Section>> {
        self.parse(page, &[("prop", "sections")])
            .await?
            .sections
            .with_context(|| format!("the wiki returned no sections for {page:?}"))
    }

    /// Returns the wikitext of one section of a page, including all of its subsections.
    ///
    /// # Errors
    /// Returns an error if the page or section does not exist or the request fails.
    pub async fn section_wikitext(&self, page: &str, index: &str) -> Result<String> {
        self.parse(page, &[("prop", "wikitext"), ("section", index)])
            .await?
            .wikitext
            .with_context(|| format!("the wiki returned no wikitext for {page:?} section {index}"))
    }

    /// Sends one `action=parse` request with the given extra parameters.
    async fn parse(&self, page: &str, params: &[(&str, &str)]) -> Result<ParseBody> {
        let mut url = Url::parse(WIKI_API_URL).context("invalid wiki API URL")?;
        url.query_pairs_mut()
            .append_pair("action", "parse")
            .append_pair("format", "json")
            .append_pair("formatversion", "2")
            .append_pair("redirects", "1")
            .append_pair("page", page)
            .extend_pairs(params);

        tokio::time::sleep(REQUEST_GAP).await;
        let response = self
            .http
            .get(url)
            .send()
            .await
            .with_context(|| format!("wiki request for {page:?} failed"))?
            .error_for_status()
            .with_context(|| format!("wiki request for {page:?} failed"))?
            .json::<ParseResponse>()
            .await
            .with_context(|| format!("could not decode the wiki response for {page:?}"))?;

        if let Some(error) = response.error {
            bail!("wiki error for {page:?}: {} ({})", error.info, error.code);
        }
        response
            .parse
            .with_context(|| format!("the wiki response for {page:?} had no parse result"))
    }
}
