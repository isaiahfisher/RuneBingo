use poise::serenity_prelude as serenity;

use crate::state::{Context, Error};

/// Name of the server role that grants bingo management without Manage Server.
pub const BINGO_ADMIN_ROLE: &str = "bingo_admin";

/// Whether a member may run bingo management commands.
///
/// Members with Manage Server or Administrator always may. Otherwise any role named
/// `bingo_admin` (compared ignoring case) is enough, so a clan can hand bingo running to a player
/// who has no other server permissions.
fn grants_access<'a>(
    permissions: serenity::Permissions,
    mut role_names: impl Iterator<Item = &'a str>,
) -> bool {
    permissions.manage_guild()
        || permissions.administrator()
        || role_names.any(|name| name.eq_ignore_ascii_case(BINGO_ADMIN_ROLE))
}

/// Poise check for every bingo management command.
///
/// Used as `check = "crate::commands::access::bingo_admin"`. When access is denied it replies
/// privately with how to get it and returns `Ok(false)`, which stops the command.
///
/// Commands carrying this check must not also set `required_permissions` or
/// `default_member_permissions`: Discord would then hide or block them from role holders who lack
/// Manage Server before this check ever runs.
pub async fn bingo_admin(ctx: Context<'_>) -> Result<bool, Error> {
    let Some(member) = ctx.author_member().await else {
        return Ok(false);
    };
    let permissions = member.permissions.unwrap_or_default();
    let role_names: Vec<String> = match ctx.guild() {
        Some(guild) => member
            .roles
            .iter()
            .filter_map(|id| guild.roles.get(id).map(|role| role.name.clone()))
            .collect(),
        None => Vec::new(),
    };

    if grants_access(permissions, role_names.iter().map(String::as_str)) {
        return Ok(true);
    }

    ctx.send(
        poise::CreateReply::default()
            .content(format!(
                "You need the Manage Server permission or a role named `{BINGO_ADMIN_ROLE}` to use this command."
            ))
            .ephemeral(true),
    )
    .await?;
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manage_server_is_enough() {
        assert!(grants_access(
            serenity::Permissions::MANAGE_GUILD,
            std::iter::empty()
        ));
    }

    #[test]
    fn administrator_is_enough() {
        assert!(grants_access(
            serenity::Permissions::ADMINISTRATOR,
            std::iter::empty()
        ));
    }

    #[test]
    fn the_bingo_admin_role_is_enough_in_any_case() {
        for name in ["bingo_admin", "Bingo_Admin", "BINGO_ADMIN"] {
            assert!(grants_access(
                serenity::Permissions::empty(),
                ["Members", name].into_iter()
            ));
        }
    }

    #[test]
    fn other_roles_and_permissions_are_not() {
        assert!(!grants_access(
            serenity::Permissions::SEND_MESSAGES | serenity::Permissions::KICK_MEMBERS,
            ["Members", "bingo admin", "bingo_admins"].into_iter()
        ));
    }
}
