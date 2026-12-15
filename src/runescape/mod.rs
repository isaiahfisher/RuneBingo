/// Thin wrapper around a shared `reqwest::Client` for calling the RS3 Platform API.
///
/// Endpoints will be added once the Platform API's authentication and data shapes
/// have been reviewed.
#[derive(Clone)]
pub struct RunescapeClient {
    #[allow(dead_code)]
    http: reqwest::Client,
}

impl RunescapeClient {
    /// Creates a client that reuses the given `reqwest::Client` connection pool.
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
}
