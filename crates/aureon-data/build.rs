//! Force a rebuild when the migrations change.
//!
//! `sqlx::migrate!()` embeds the migration files at **compile time**, and
//! cargo has no idea a `.sql` file was added — nothing in the Rust sources
//! changed. Without this, a binary can be built against an older set of
//! migrations and silently skip the newest one: the server starts, reports
//! migrations as successful, and then fails on the first query against the
//! missing table.
//!
//! That is exactly what happened once here, so it is pinned down rather than
//! left to be rediscovered.

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
