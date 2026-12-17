use anyhow::Result;
use sqlx::PgPool;

use crate::db::participants::linking::LinkOutcome;
use crate::db::participants::{self, Participant};
use crate::db::relinks::{self, ApproveOutcome, PendingRelink};
use crate::runescape::RunescapeClient;
use crate::runescape::verification::{NameCheck, check_name};

/// What came of trying to attach a RuneScape name to a sign-up.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkResult {
    Linked { name: String },
    NameTaken { name: String },
    NotFound { name: String },
    Unavailable { name: String },
    NoUsableName { reason: Option<String> },
}

/// What came of asking to change an already linked RuneScape name.
#[derive(Debug, PartialEq, Eq)]
pub enum RelinkResult {
    Requested { name: String, current: String },
    AlreadyLinked { name: String },
    Failed(LinkResult),
}

/// What came of an admin approving a relink request.
#[derive(Debug, PartialEq, Eq)]
pub enum ApprovalResult {
    Approved,
    NameNotFound,
    Unavailable,
    NameTaken,
    NotPending,
}

/// Checks a cleaned name with the RuneScape API and links it only if the player was found.
///
/// A name that fails the check is never stored.
///
/// # Errors
/// Returns an error if a database query fails.
pub async fn attach_name(
    pool: &PgPool,
    client: &RunescapeClient,
    participant_id: i64,
    name: String,
) -> Result<LinkResult> {
    Ok(match check_name(client, &name).await {
        NameCheck::Found => {
            match participants::linking::link_name(pool, participant_id, &name).await? {
                LinkOutcome::Linked => LinkResult::Linked { name },
                LinkOutcome::NameTaken => LinkResult::NameTaken { name },
            }
        }
        NameCheck::NotFound => LinkResult::NotFound { name },
        NameCheck::Unavailable => LinkResult::Unavailable { name },
    })
}

/// Files a request to change the name linked to a sign-up, after checking the new name.
///
/// The name goes through the same checks as a first link, and a name already used by another
/// player is refused straight away. The linked name only changes when an admin approves.
///
/// # Errors
/// Returns an error if a database query fails.
pub async fn request_relink(
    pool: &PgPool,
    client: &RunescapeClient,
    participant: &Participant,
    current: &str,
    name: String,
) -> Result<RelinkResult> {
    if name.eq_ignore_ascii_case(current) {
        return Ok(RelinkResult::AlreadyLinked { name });
    }

    match check_name(client, &name).await {
        NameCheck::NotFound => return Ok(RelinkResult::Failed(LinkResult::NotFound { name })),
        NameCheck::Unavailable => {
            return Ok(RelinkResult::Failed(LinkResult::Unavailable { name }));
        }
        NameCheck::Found => {}
    }

    if participants::linking::name_in_use(pool, participant.bingo_id, participant.id, &name).await?
    {
        return Ok(RelinkResult::Failed(LinkResult::NameTaken { name }));
    }

    relinks::request(pool, participant.id, &name, Some(current)).await?;
    Ok(RelinkResult::Requested {
        name,
        current: current.to_string(),
    })
}

/// Approves a relink request after checking its name with the RuneScape API again.
///
/// The name may have changed since the request was made. If the player cannot be found or the API
/// does not answer, nothing changes and the request stays open.
///
/// # Errors
/// Returns an error if a database query fails.
pub async fn approve_relink(
    pool: &PgPool,
    client: &RunescapeClient,
    request: &PendingRelink,
    admin_id: i64,
) -> Result<ApprovalResult> {
    match check_name(client, &request.requested_name).await {
        NameCheck::NotFound => return Ok(ApprovalResult::NameNotFound),
        NameCheck::Unavailable => return Ok(ApprovalResult::Unavailable),
        NameCheck::Found => {}
    }

    Ok(match relinks::approve(pool, request.id, admin_id).await? {
        ApproveOutcome::Approved => ApprovalResult::Approved,
        ApproveOutcome::NameTaken => ApprovalResult::NameTaken,
        ApproveOutcome::NotPending => ApprovalResult::NotPending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::participants::Participant;
    use crate::test_support::{insert_bingo, join_player, runescape_server};
    use sqlx::PgPool;

    async fn stored(pool: &PgPool, participant: &Participant) -> Participant {
        participants::find(pool, participant.bingo_id, participant.discord_id)
            .await
            .unwrap()
            .unwrap()
    }

    async fn linked_player(
        pool: &PgPool,
        bingo_id: i64,
        discord_id: i64,
        name: &str,
    ) -> Participant {
        let player = join_player(pool, bingo_id, discord_id).await;
        participants::linking::link_name(pool, player.id, name)
            .await
            .unwrap();
        stored(pool, &player).await
    }

    #[sqlx::test]
    async fn a_found_name_is_linked(pool: PgPool) {
        let server = runescape_server().await;
        server.player_found("Example").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = join_player(&pool, bingo_id, 1).await;

        let result = attach_name(&pool, &server.client(), player.id, "Example".to_string())
            .await
            .unwrap();

        assert_eq!(
            result,
            LinkResult::Linked {
                name: "Example".to_string()
            }
        );
        assert_eq!(
            stored(&pool, &player).await.runescape_name.as_deref(),
            Some("Example")
        );
    }

    #[sqlx::test]
    async fn a_name_that_is_not_found_is_never_stored(pool: PgPool) {
        let server = runescape_server().await;
        server.player_missing("Nobody").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = join_player(&pool, bingo_id, 1).await;

        let result = attach_name(&pool, &server.client(), player.id, "Nobody".to_string())
            .await
            .unwrap();

        assert_eq!(
            result,
            LinkResult::NotFound {
                name: "Nobody".to_string()
            }
        );
        assert_eq!(stored(&pool, &player).await.runescape_name, None);
    }

    #[sqlx::test]
    async fn an_api_outage_is_reported_and_nothing_is_stored(pool: PgPool) {
        let server = runescape_server().await;
        server.api_down().await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = join_player(&pool, bingo_id, 1).await;

        let result = attach_name(&pool, &server.client(), player.id, "Example".to_string())
            .await
            .unwrap();

        assert_eq!(
            result,
            LinkResult::Unavailable {
                name: "Example".to_string()
            }
        );
        assert_eq!(stored(&pool, &player).await.runescape_name, None);
    }

    #[sqlx::test]
    async fn a_name_another_player_has_is_reported_as_taken(pool: PgPool) {
        let server = runescape_server().await;
        server.player_found("Example").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        linked_player(&pool, bingo_id, 1, "example").await;
        let second = join_player(&pool, bingo_id, 2).await;

        let result = attach_name(&pool, &server.client(), second.id, "Example".to_string())
            .await
            .unwrap();

        assert_eq!(
            result,
            LinkResult::NameTaken {
                name: "Example".to_string()
            }
        );
    }

    #[sqlx::test]
    async fn relinking_to_the_current_name_makes_no_request_and_no_api_call(pool: PgPool) {
        let server = runescape_server().await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = linked_player(&pool, bingo_id, 1, "Example").await;

        let result = request_relink(
            &pool,
            &server.client(),
            &player,
            "Example",
            "EXAMPLE".to_string(),
        )
        .await
        .unwrap();

        assert_eq!(
            result,
            RelinkResult::AlreadyLinked {
                name: "EXAMPLE".to_string()
            }
        );
        assert_eq!(relinks::count_pending(&pool, bingo_id).await.unwrap(), 0);
    }

    #[sqlx::test]
    async fn a_valid_new_name_files_a_request_and_keeps_the_old_name(pool: PgPool) {
        let server = runescape_server().await;
        server.player_found("Test Player").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = linked_player(&pool, bingo_id, 1, "Example").await;

        let result = request_relink(
            &pool,
            &server.client(),
            &player,
            "Example",
            "Test Player".to_string(),
        )
        .await
        .unwrap();

        assert_eq!(
            result,
            RelinkResult::Requested {
                name: "Test Player".to_string(),
                current: "Example".to_string()
            }
        );
        assert_eq!(
            stored(&pool, &player).await.runescape_name.as_deref(),
            Some("Example")
        );
        let pending = relinks::find_pending(&pool, bingo_id, 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pending.requested_name, "Test Player");
    }

    #[sqlx::test]
    async fn a_relink_to_a_missing_player_or_a_taken_name_files_nothing(pool: PgPool) {
        let server = runescape_server().await;
        server.player_missing("Nobody").await;
        server.player_found("Taken").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let player = linked_player(&pool, bingo_id, 1, "Example").await;
        linked_player(&pool, bingo_id, 2, "Taken").await;
        let client = server.client();

        let missing = request_relink(&pool, &client, &player, "Example", "Nobody".to_string())
            .await
            .unwrap();
        let taken = request_relink(&pool, &client, &player, "Example", "Taken".to_string())
            .await
            .unwrap();

        assert_eq!(
            missing,
            RelinkResult::Failed(LinkResult::NotFound {
                name: "Nobody".to_string()
            })
        );
        assert_eq!(
            taken,
            RelinkResult::Failed(LinkResult::NameTaken {
                name: "Taken".to_string()
            })
        );
        assert_eq!(relinks::count_pending(&pool, bingo_id).await.unwrap(), 0);
    }

    async fn open_request(pool: &PgPool, bingo_id: i64, requested: &str) -> PendingRelink {
        let player = linked_player(pool, bingo_id, 1, "Example").await;
        relinks::request(pool, player.id, requested, Some("Example"))
            .await
            .unwrap();
        relinks::find_pending(pool, bingo_id, 1)
            .await
            .unwrap()
            .unwrap()
    }

    #[sqlx::test]
    async fn approving_checks_the_name_again_and_applies_it(pool: PgPool) {
        let server = runescape_server().await;
        server.player_found("Test Player").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let request = open_request(&pool, bingo_id, "Test Player").await;

        let result = approve_relink(&pool, &server.client(), &request, 99)
            .await
            .unwrap();

        assert_eq!(result, ApprovalResult::Approved);
        let player = participants::find(&pool, bingo_id, 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(player.runescape_name.as_deref(), Some("Test Player"));
    }

    #[sqlx::test]
    async fn approving_a_name_that_no_longer_resolves_leaves_everything_as_it_was(pool: PgPool) {
        let server = runescape_server().await;
        server.player_missing("Test Player").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let request = open_request(&pool, bingo_id, "Test Player").await;

        let result = approve_relink(&pool, &server.client(), &request, 99)
            .await
            .unwrap();

        assert_eq!(result, ApprovalResult::NameNotFound);
        let player = participants::find(&pool, bingo_id, 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(player.runescape_name.as_deref(), Some("Example"));
        assert!(
            relinks::find_pending(&pool, bingo_id, 1)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[sqlx::test]
    async fn approving_during_an_api_outage_changes_nothing(pool: PgPool) {
        let server = runescape_server().await;
        server.api_down().await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let request = open_request(&pool, bingo_id, "Test Player").await;

        let result = approve_relink(&pool, &server.client(), &request, 99)
            .await
            .unwrap();

        assert_eq!(result, ApprovalResult::Unavailable);
        assert!(
            relinks::find_pending(&pool, bingo_id, 1)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[sqlx::test]
    async fn approving_a_name_someone_took_meanwhile_is_reported(pool: PgPool) {
        let server = runescape_server().await;
        server.player_found("Test Player").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let request = open_request(&pool, bingo_id, "Test Player").await;
        linked_player(&pool, bingo_id, 2, "test player").await;

        let result = approve_relink(&pool, &server.client(), &request, 99)
            .await
            .unwrap();

        assert_eq!(result, ApprovalResult::NameTaken);
    }

    #[sqlx::test]
    async fn approving_twice_reports_the_second_as_not_pending(pool: PgPool) {
        let server = runescape_server().await;
        server.player_found("Test Player").await;
        let bingo_id = insert_bingo(&pool, "Winter").await;
        let request = open_request(&pool, bingo_id, "Test Player").await;
        let client = server.client();

        approve_relink(&pool, &client, &request, 99).await.unwrap();
        let again = approve_relink(&pool, &client, &request, 99).await.unwrap();

        assert_eq!(again, ApprovalResult::NotPending);
    }
}
