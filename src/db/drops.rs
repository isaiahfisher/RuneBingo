use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use crate::db::bingos::CountingWindow;

/// A sign-up the poller should fetch drops for: the RuneScape name to poll, the window in which
/// that sign-up's drops count, and its bingo and when that ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollTarget {
    pub participant_id: i64,
    pub bingo_id: i64,
    pub runescape_name: String,
    pub window: CountingWindow,
    pub bingo_ends_at: DateTime<Utc>,
}

/// A drop to store for one sign-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NewDrop {
    pub participant_id: i64,
    pub item_id: i64,
    pub occurred_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct TargetRow {
    participant_id: i64,
    bingo_id: i64,
    runescape_name: String,
    bingo_starts_at: DateTime<Utc>,
    bingo_ends_at: DateTime<Utc>,
    signed_up_at: DateTime<Utc>,
    rejoined_at: Option<DateTime<Utc>>,
}

/// Counts the drops recorded for a participant.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_for_participant(pool: &PgPool, participant_id: i64) -> Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM pvm_bingo.player_drops WHERE participant_id = $1")
        .bind(participant_id)
        .fetch_one(pool)
        .await
        .with_context(|| format!("failed to count the drops of participant {participant_id}"))
}

/// The sign-ups to poll at `now`: linked, not removed, in a bingo that has started and ended no
/// more than `after_end` ago.
///
/// `after_end` keeps a bingo in the list long enough for its final polls. Which players are
/// actually due is decided by the poller, not here.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn poll_targets(
    pool: &PgPool,
    now: DateTime<Utc>,
    after_end: Duration,
) -> Result<Vec<PollTarget>> {
    let rows = sqlx::query_as::<_, TargetRow>(
        "SELECT p.id AS participant_id, p.bingo_id, p.runescape_name,
                b.starts_at AS bingo_starts_at, b.ends_at AS bingo_ends_at,
                p.created_at AS signed_up_at, p.rejoined_at
         FROM pvm_bingo.bingo_participants p
         JOIN pvm_bingo.bingos b ON b.id = p.bingo_id
         WHERE p.runescape_name IS NOT NULL
           AND p.removed_at IS NULL
           AND b.starts_at <= $1
           AND b.ends_at >= $2",
    )
    .bind(now)
    .bind(now - after_end)
    .fetch_all(pool)
    .await
    .context("failed to list the sign-ups to poll")?;

    Ok(rows
        .into_iter()
        .map(|row| PollTarget {
            participant_id: row.participant_id,
            bingo_id: row.bingo_id,
            runescape_name: row.runescape_name,
            window: CountingWindow::for_participant(
                row.bingo_starts_at,
                row.bingo_ends_at,
                row.signed_up_at,
                row.rejoined_at,
                None,
            ),
            bingo_ends_at: row.bingo_ends_at,
        })
        .collect())
}

/// Stores drops, skipping any already stored for the same sign-up, item and time.
///
/// Returns how many were new, so polling the same events again stores nothing.
///
/// # Errors
/// Returns an error if a sign-up or item does not exist or the query fails.
pub async fn insert(pool: &PgPool, drops: &[NewDrop]) -> Result<u64> {
    if drops.is_empty() {
        return Ok(0);
    }
    let participants: Vec<i64> = drops.iter().map(|drop| drop.participant_id).collect();
    let items: Vec<i64> = drops.iter().map(|drop| drop.item_id).collect();
    let times: Vec<DateTime<Utc>> = drops.iter().map(|drop| drop.occurred_at).collect();
    let done = sqlx::query(
        "INSERT INTO pvm_bingo.player_drops (participant_id, item_id, occurred_at)
         SELECT * FROM UNNEST($1::BIGINT[], $2::BIGINT[], $3::TIMESTAMPTZ[])
         ON CONFLICT DO NOTHING",
    )
    .bind(&participants)
    .bind(&items)
    .bind(&times)
    .execute(pool)
    .await
    .with_context(|| format!("failed to store {} drops", drops.len()))?;
    Ok(done.rows_affected())
}
