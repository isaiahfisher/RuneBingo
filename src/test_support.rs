use chrono::{DateTime, Utc};
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::db::bingos::Bingo;
use crate::db::participants::{self, JoinOutcome, Participant};
use crate::runescape::RunescapeClient;

/// Parses an RFC 3339 timestamp such as `2026-12-03T00:00:00Z`.
pub fn at(timestamp: &str) -> DateTime<Utc> {
    timestamp.parse().expect("test timestamp is valid")
}

/// A free bingo called Winter running from 3 December 2026 to 3 January 2027, with a 3x3 board
/// and no team size.
///
/// Tests override what they care about with struct update syntax, such as
/// `Bingo { member_fee: 2_000_000, ..bingo() }`, so a new column only needs adding here.
pub fn bingo() -> Bingo {
    Bingo {
        id: 1,
        name: "Winter".to_string(),
        guild_id: 1,
        starts_at: at("2026-12-03T00:00:00Z"),
        ends_at: at("2027-01-03T00:00:00Z"),
        board_rows: 3,
        board_columns: 3,
        member_fee: 0,
        guest_fee: 0,
        team_size: None,
    }
}

/// An active, unpaid guest of bingo 1 with no RuneScape name linked, signed up on the first day.
///
/// Override fields with struct update syntax, so a new column only needs adding here.
pub fn participant() -> Participant {
    Participant {
        id: 1,
        bingo_id: 1,
        discord_id: 42,
        runescape_name: None,
        created_at: at("2026-12-03T00:00:00Z"),
        is_clan_member: false,
        paid_at: None,
        paid_by: None,
        removed_at: None,
        removed_by: None,
        rejoined_at: None,
    }
}

/// Inserts a bingo into the database, from 1 December 2026 to 8 January 2027 with a 3x3 board,
/// and returns its id.
pub async fn insert_bingo(pool: &PgPool, name: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO pvm_bingo.bingos (name, guild_id, starts_at, ends_at, board_rows, board_columns)
         VALUES ($1, 1, '2026-12-01T00:00:00Z', '2027-01-08T00:00:00Z', 3, 3) RETURNING id",
    )
    .bind(name)
    .fetch_one(pool)
    .await
    .expect("test bingo is inserted")
}

/// Signs a new guest up to a bingo and returns the participant.
pub async fn join_player(pool: &PgPool, bingo_id: i64, discord_id: i64) -> Participant {
    match participants::join(pool, bingo_id, discord_id, false)
        .await
        .expect("test player joins")
    {
        JoinOutcome::Joined(participant) => participant,
        JoinOutcome::AlreadyJoined(_) => panic!("expected a fresh join"),
    }
}

const API_PATH: &str = "/m=adventurers-log/api/v1";

/// A fake RuneScape Platform API on a local port, with helpers to say which players exist.
pub struct MockRunescape {
    server: MockServer,
}

/// Starts a fake RuneScape API that knows no players until told about them.
pub async fn runescape_server() -> MockRunescape {
    MockRunescape {
        server: MockServer::start().await,
    }
}

impl MockRunescape {
    /// A client pointed at this fake API.
    pub fn client(&self) -> RunescapeClient {
        RunescapeClient::with_base_url(&format!("{}{API_PATH}", self.server.uri()))
            .expect("test client builds")
    }

    /// Makes the API return an empty but valid Event Log for a player.
    pub async fn player_found(&self, name: &str) {
        let body = format!(r#"{{"name":"{name}","events":[]}}"#);
        Mock::given(method("GET"))
            .and(path(format!(
                "{API_PATH}/playerEvents/{}",
                name.replace(' ', "%20")
            )))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
            .mount(&self.server)
            .await;
    }

    /// Makes the API report `PLAYER_NOT_FOUND` for a player.
    pub async fn player_missing(&self, name: &str) {
        Mock::given(method("GET"))
            .and(path(format!(
                "{API_PATH}/playerEvents/{}",
                name.replace(' ', "%20")
            )))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_raw(r#"{"error":"PLAYER_NOT_FOUND"}"#, "application/json"),
            )
            .mount(&self.server)
            .await;
    }

    /// Makes every request fail with a server error.
    pub async fn api_down(&self) {
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&self.server)
            .await;
    }
}
