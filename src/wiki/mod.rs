pub mod import;
pub mod parse;

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde::Deserialize;

use crate::wiki::parse::Section;

/// The `User-Agent` sent to the RuneScape Wiki, which asks API clients to identify themselves.
const USER_AGENT: &str = concat!("RuneBingo/", env!("CARGO_PKG_VERSION"), " wiki client");

/// The only host images are downloaded from.
const IMAGE_HOST: &str = "runescape.wiki";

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

/// The body of a `query` request for image information, or the error the API returns instead.
#[derive(Deserialize)]
struct QueryResponse {
    query: Option<QueryBody>,
    error: Option<ApiError>,
}

/// The pages a `query` found, with how the requested titles were normalised or redirected.
#[derive(Deserialize)]
struct QueryBody {
    #[serde(default)]
    normalized: Vec<Renamed>,
    #[serde(default)]
    redirects: Vec<Renamed>,
    #[serde(default)]
    pages: Vec<ImagePage>,
}

/// A requested title the API answered under another title.
#[derive(Deserialize)]
struct Renamed {
    from: String,
    to: String,
}

/// A file page and its image, which is absent when the file does not exist.
#[derive(Deserialize)]
struct ImagePage {
    title: String,
    #[serde(default)]
    imageinfo: Vec<ImageInfo>,
}

/// Where a file's image can be downloaded.
#[derive(Deserialize)]
struct ImageInfo {
    url: String,
}

/// The body of a `list=search` request, or the error the API returns instead.
#[derive(Deserialize)]
struct SearchResponse {
    query: Option<SearchBody>,
    error: Option<ApiError>,
}

/// The pages a full-text or title-prefix search found, best match first.
#[derive(Deserialize)]
struct SearchBody {
    #[serde(default)]
    search: Vec<SearchHit>,
    #[serde(default)]
    prefixsearch: Vec<SearchHit>,
}

/// One page a search found.
#[derive(Deserialize)]
struct SearchHit {
    title: String,
}

/// A MediaWiki API error, such as `missingtitle` for a page that does not exist.
#[derive(Deserialize)]
struct ApiError {
    code: String,
    info: String,
}

/// The name of a PNG file page title, such as `Araxyte pet` for `File:Araxyte pet.png`, or
/// `None` for any other page.
fn png_file_name(title: &str) -> Option<String> {
    let name = title.strip_prefix("File:")?;
    let stem = name
        .strip_suffix(".png")
        .or_else(|| name.strip_suffix(".PNG"))?;
    (!stem.is_empty()).then(|| stem.to_string())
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

    /// Looks up file titles such as `File:Bandos hilt.png` in one request, at most 50 at a time.
    ///
    /// Returns every requested title with the URL of its image, following the API's title
    /// normalisation and redirects, or `None` when the wiki has no such file.
    ///
    /// # Errors
    /// Returns an error if the request fails or the API reports an error.
    pub async fn image_urls(&self, titles: &[String]) -> Result<HashMap<String, Option<String>>> {
        let mut url = Url::parse(WIKI_API_URL).context("invalid wiki API URL")?;
        url.query_pairs_mut()
            .append_pair("action", "query")
            .append_pair("format", "json")
            .append_pair("formatversion", "2")
            .append_pair("redirects", "1")
            .append_pair("prop", "imageinfo")
            .append_pair("iiprop", "url")
            .append_pair("titles", &titles.join("|"));

        tokio::time::sleep(REQUEST_GAP).await;
        let response = self
            .http
            .get(url)
            .send()
            .await
            .context("wiki image lookup failed")?
            .error_for_status()
            .context("wiki image lookup failed")?
            .json::<QueryResponse>()
            .await
            .context("could not decode the wiki image lookup")?;
        if let Some(error) = response.error {
            bail!(
                "wiki error looking up images: {} ({})",
                error.info,
                error.code
            );
        }
        let body = response
            .query
            .context("the wiki image lookup had no query result")?;
        let renamed = |title: &str, list: &[Renamed]| {
            list.iter()
                .find(|entry| entry.from == title)
                .map(|entry| entry.to.clone())
                .unwrap_or_else(|| title.to_string())
        };
        Ok(titles
            .iter()
            .map(|title| {
                let found = renamed(&renamed(title, &body.normalized), &body.redirects);
                let url = body
                    .pages
                    .iter()
                    .find(|page| page.title == found)
                    .and_then(|page| page.imageinfo.first())
                    .map(|info| info.url.clone());
                (title.clone(), url)
            })
            .collect())
    }

    /// Searches the wiki's files for `query` and returns the names of up to `limit` PNG files,
    /// best match first, without their `File:` prefix and `.png` ending. With `prefix`, only
    /// files whose names start with `query` are found; otherwise the search is full text.
    ///
    /// # Errors
    /// Returns an error if the request fails or the API reports an error.
    pub async fn search_png_files(
        &self,
        query: &str,
        limit: usize,
        prefix: bool,
    ) -> Result<Vec<String>> {
        let mut url = Url::parse(WIKI_API_URL).context("invalid wiki API URL")?;
        let fetched = (limit * 2).max(1).to_string();
        url.query_pairs_mut()
            .append_pair("action", "query")
            .append_pair("format", "json")
            .append_pair("formatversion", "2");
        if prefix {
            url.query_pairs_mut()
                .append_pair("list", "prefixsearch")
                .append_pair("psnamespace", "6")
                .append_pair("pslimit", &fetched)
                .append_pair("pssearch", query);
        } else {
            url.query_pairs_mut()
                .append_pair("list", "search")
                .append_pair("srnamespace", "6")
                .append_pair("srlimit", &fetched)
                .append_pair("srsearch", query);
        }

        tokio::time::sleep(REQUEST_GAP).await;
        let response = self
            .http
            .get(url)
            .send()
            .await
            .context("wiki file search failed")?
            .error_for_status()
            .context("wiki file search failed")?
            .json::<SearchResponse>()
            .await
            .context("could not decode the wiki file search")?;
        if let Some(error) = response.error {
            bail!(
                "wiki error searching files: {} ({})",
                error.info,
                error.code
            );
        }
        Ok(response
            .query
            .map(|body| body.prefixsearch.into_iter().chain(body.search).collect())
            .unwrap_or_else(Vec::new)
            .into_iter()
            .filter_map(|hit| png_file_name(&hit.title))
            .take(limit)
            .collect())
    }

    /// Downloads an image file from the wiki, refusing any other host.
    ///
    /// # Errors
    /// Returns an error if the URL is not an HTTPS address on the wiki or the download fails.
    pub async fn download(&self, url: &str) -> Result<Vec<u8>> {
        let parsed = Url::parse(url).with_context(|| format!("invalid image URL {url:?}"))?;
        if parsed.scheme() != "https" || parsed.host_str() != Some(IMAGE_HOST) {
            bail!("refusing to download an image from {url:?}");
        }
        tokio::time::sleep(REQUEST_GAP).await;
        let bytes = self
            .http
            .get(parsed)
            .send()
            .await
            .with_context(|| format!("download of {url:?} failed"))?
            .error_for_status()
            .with_context(|| format!("download of {url:?} failed"))?
            .bytes()
            .await
            .with_context(|| format!("download of {url:?} failed"))?;
        Ok(bytes.to_vec())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_png_file_titles_give_a_name() {
        assert_eq!(
            png_file_name("File:Araxyte pet.png").as_deref(),
            Some("Araxyte pet")
        );
        assert_eq!(png_file_name("File:Araxyte pet.gif"), None);
        assert_eq!(png_file_name("Araxyte pet"), None);
        assert_eq!(png_file_name("File:.png"), None);
    }
}
