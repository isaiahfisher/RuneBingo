/// Tells cargo to rebuild whenever a migration file is added or changed.
///
/// `sqlx::migrate!` embeds the `migrations/` directory at compile time, and cargo
/// does not track that directory on its own, so without this a new migration
/// would be silently missing from the compiled binary.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
