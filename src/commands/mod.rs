mod ping;

use crate::state::{Data, Error};

/// Returns every slash command the bot exposes, for registration with poise.
pub fn all() -> Vec<poise::Command<Data, Error>> {
    vec![ping::ping()]
}
