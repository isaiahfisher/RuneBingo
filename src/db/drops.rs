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

/// A participant's drop that still counts, as listed for an admin to pick from.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredDrop {
    pub id: i64,
    pub item_name: String,
    pub occurred_at: DateTime<Utc>,
    pub added_by: Option<i64>,
}

/// Counts the drops recorded for a participant that an admin has not removed.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn count_for_participant(pool: &PgPool, participant_id: i64) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM pvm_bingo.player_drops
         WHERE participant_id = $1 AND removed_at IS NULL",
    )
    .bind(participant_id)
    .fetch_one(pool)
    .await
    .with_context(|| format!("failed to count the drops of participant {participant_id}"))
}

/// Stores drops an admin added by hand, one per moment in `times`, all of one item for one
/// participant. Returns how many were new: a moment already holding that item for that
/// participant, removed or not, is skipped.
///
/// # Errors
/// Returns an error if the participant or item does not exist or the query fails.
pub async fn add_manual(
    pool: &PgPool,
    participant_id: i64,
    item_id: i64,
    times: &[DateTime<Utc>],
    added_by: i64,
) -> Result<u64> {
    let done = sqlx::query(
        "INSERT INTO pvm_bingo.player_drops (participant_id, item_id, occurred_at, added_by)
         SELECT $1, $2, occurred_at, $4 FROM UNNEST($3::TIMESTAMPTZ[]) AS t (occurred_at)
         ON CONFLICT DO NOTHING",
    )
    .bind(participant_id)
    .bind(item_id)
    .bind(times)
    .bind(added_by)
    .execute(pool)
    .await
    .with_context(|| format!("failed to add drops for participant {participant_id}"))?;
    Ok(done.rows_affected())
}

/// A participant's most recent drops that still count, newest first, optionally only of one item.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn recent_for_participant(
    pool: &PgPool,
    participant_id: i64,
    item_id: Option<i64>,
    limit: i64,
) -> Result<Vec<StoredDrop>> {
    sqlx::query_as::<_, StoredDrop>(
        "SELECT d.id, i.name AS item_name, d.occurred_at, d.added_by
         FROM pvm_bingo.player_drops d
         JOIN pvm_bingo.items i ON i.id = d.item_id
         WHERE d.participant_id = $1 AND d.removed_at IS NULL
           AND ($2::BIGINT IS NULL OR d.item_id = $2)
         ORDER BY d.occurred_at DESC, d.id DESC
         LIMIT $3",
    )
    .bind(participant_id)
    .bind(item_id)
    .bind(limit)
    .fetch_all(pool)
    .await
    .with_context(|| format!("failed to list the drops of participant {participant_id}"))
}

/// Marks drops of one participant as removed by an admin, so they stop counting. Returns how
/// many were removed now.
///
/// The rows are kept, which also stops the poller storing the same drop again while it is still
/// in the player's Adventurer's Log. Ids of other participants' drops are ignored.
///
/// # Errors
/// Returns an error if the query fails.
pub async fn remove(
    pool: &PgPool,
    participant_id: i64,
    drop_ids: &[i64],
    removed_by: i64,
    removed_at: DateTime<Utc>,
) -> Result<u64> {
    let done = sqlx::query(
        "UPDATE pvm_bingo.player_drops SET removed_at = $4, removed_by = $3
         WHERE participant_id = $1 AND id = ANY($2) AND removed_at IS NULL",
    )
    .bind(participant_id)
    .bind(drop_ids)
    .bind(removed_by)
    .bind(removed_at)
    .execute(pool)
    .await
    .with_context(|| format!("failed to remove drops of participant {participant_id}"))?;
    Ok(done.rows_affected())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{at, insert_bingo, join_player};

    async fn item(pool: &PgPool, name: &str) -> i64 {
        sqlx::query_scalar("INSERT INTO pvm_bingo.items (name) VALUES ($1) RETURNING id")
            .bind(name)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn manual_drops_are_stored_with_who_added_them_and_skip_repeats(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = join_player(&pool, bingo_id, 1).await;
        let scale = item(&pool, "Ancient scale").await;
        let times = [at("2026-12-05T10:00:00Z"), at("2026-12-05T10:00:00.001Z")];

        assert_eq!(
            add_manual(&pool, player.id, scale, &times, 99)
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            add_manual(&pool, player.id, scale, &times, 99)
                .await
                .unwrap(),
            0
        );

        let listed = recent_for_participant(&pool, player.id, None, 25)
            .await
            .unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().all(|drop| drop.added_by == Some(99)));
        assert_eq!(listed[0].occurred_at, times[1]);
        assert_eq!(count_for_participant(&pool, player.id).await.unwrap(), 2);
    }

    #[sqlx::test]
    async fn removed_drops_stop_counting_and_are_not_stored_again(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = join_player(&pool, bingo_id, 1).await;
        let other = join_player(&pool, bingo_id, 2).await;
        let core = item(&pool, "Glacor core").await;
        let drop = NewDrop {
            participant_id: player.id,
            item_id: core,
            occurred_at: at("2026-12-05T10:00:00Z"),
        };
        insert(&pool, &[drop]).await.unwrap();
        let id = recent_for_participant(&pool, player.id, Some(core), 25)
            .await
            .unwrap()[0]
            .id;

        assert_eq!(
            remove(&pool, other.id, &[id], 99, at("2026-12-06T00:00:00Z"))
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            remove(&pool, player.id, &[id], 99, at("2026-12-06T00:00:00Z"))
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            remove(&pool, player.id, &[id], 99, at("2026-12-06T00:00:00Z"))
                .await
                .unwrap(),
            0
        );

        assert!(
            recent_for_participant(&pool, player.id, None, 25)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(count_for_participant(&pool, player.id).await.unwrap(), 0);
        assert_eq!(insert(&pool, &[drop]).await.unwrap(), 0);
    }

    #[sqlx::test]
    async fn the_recent_list_can_be_limited_to_one_item(pool: PgPool) {
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = join_player(&pool, bingo_id, 1).await;
        let core = item(&pool, "Glacor core").await;
        let scale = item(&pool, "Ancient scale").await;
        add_manual(&pool, player.id, core, &[at("2026-12-05T10:00:00Z")], 99)
            .await
            .unwrap();
        add_manual(&pool, player.id, scale, &[at("2026-12-05T11:00:00Z")], 99)
            .await
            .unwrap();

        let cores = recent_for_participant(&pool, player.id, Some(core), 25)
            .await
            .unwrap();

        assert_eq!(cores.len(), 1);
        assert_eq!(cores[0].item_name, "Glacor core");
    }
}
