//! A real PostgreSQL for the integration tests.
//!
//! Shared by every `postgres_*.rs` test file. A server is downloaded and
//! started for the run, so this is reproducible on a fresh machine rather than
//! depending on someone having Postgres installed; the download is cached
//! after the first run.
//!
//! Set `AUREON_TEST_DATABASE_URL` to use an existing server instead — CI does,
//! with a service container. Either way each test gets its own database, so
//! they run in parallel and none inherits another's tables.

// Each test binary uses a different part of this module.
#![allow(dead_code)]

use sqlx::PgPool;
use uuid::Uuid;

/// A running database plus the pool connected to it.
///
/// The server handle must outlive the pool: dropping it stops Postgres, and a
/// pool against a stopped server produces confusing connection errors rather
/// than a clear failure.
pub struct TestDatabase {
    pub pool: PgPool,
    server: Option<postgresql_embedded::PostgreSQL>,
}

/// Where the downloaded server binaries live.
///
/// Persistent on purpose. The crate's default installation is temporary and is
/// deleted when the handle drops, so every run would re-download — and the
/// first thing that fails offline is the download, which would silently skip
/// the whole suite.
fn installation_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.tmp/postgresql")
}

/// Whether a missing database should fail rather than skip.
///
/// Set `AUREON_REQUIRE_DATABASE=1` in CI. Without it a sandbox with no network
/// skips, which is reasonable locally but must never be how CI reports green.
fn database_required() -> bool {
    std::env::var("AUREON_REQUIRE_DATABASE")
        .map(|value| matches!(value.as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

fn skip_or_fail(reason: &str) -> Option<TestDatabase> {
    if database_required() {
        panic!("AUREON_REQUIRE_DATABASE is set but no database is available: {reason}");
    }
    // Loud on purpose: a silently skipped suite reads as a passing one.
    eprintln!("\n  SKIPPED: no PostgreSQL available ({reason})");
    eprintln!("  These tests verify SQL that the compiler cannot check.");
    eprintln!("  Set AUREON_TEST_DATABASE_URL, or allow the binary download.\n");
    None
}

/// Point a connection URL at a different database on the same server.
///
/// The database name is the last path segment, so this swaps that and leaves
/// the credentials, host, port and query string alone.
pub fn with_database_name(url: &str, name: &str) -> String {
    let (prefix, rest) = match url.rsplit_once('/') {
        Some(parts) => parts,
        None => return url.to_string(),
    };
    match rest.split_once('?') {
        Some((_, query)) => format!("{prefix}/{name}?{query}"),
        None => format!("{prefix}/{name}"),
    }
}

/// A fresh, migrated database, or `None` when one cannot be started.
pub async fn database() -> Option<TestDatabase> {
    // An externally-provided server wins, so CI can use a service container.
    if let Ok(url) = std::env::var("AUREON_TEST_DATABASE_URL") {
        let admin = PgPool::connect(&url)
            .await
            .expect("AUREON_TEST_DATABASE_URL should be reachable");

        // Each test gets its own database on that server. Sharing one would
        // make the "fresh database" assertions a lie -- the second test to run
        // would find the tables already there -- and would let tests running in
        // parallel see each other's rows.
        let name = format!("aureon_test_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE DATABASE \"{name}\""))
            .execute(&admin)
            .await
            .expect("the test role should be allowed to create databases");
        admin.close().await;

        let pool = PgPool::connect(&with_database_name(&url, &name))
            .await
            .expect("the freshly created database should accept a connection");
        aureon_data::run_migrations(&pool)
            .await
            .expect("every migration should apply to a fresh database");
        return Some(TestDatabase { pool, server: None });
    }

    let settings = postgresql_embedded::Settings {
        installation_dir: installation_dir(),
        // The Zonky distribution. Despite the GitHub-shaped identifier, the
        // archives come from Maven Central -- which matters because the GitHub
        // releases API is rate limited per IP and returns 403 long before any
        // download starts.
        releases_url: "https://github.com/zonkyio/embedded-postgres-binaries".to_string(),
        // The data directory is still throwaway: each run wants a clean
        // database, only the binaries are worth keeping.
        temporary: true,
        ..postgresql_embedded::Settings::default()
    };

    let mut server = postgresql_embedded::PostgreSQL::new(settings);
    if let Err(error) = server.setup().await {
        return skip_or_fail(&format!("setup failed: {error}"));
    }
    if let Err(error) = server.start().await {
        return skip_or_fail(&format!("start failed: {error}"));
    }

    let name = "aureon_test";
    if server.database_exists(name).await.unwrap_or(false) {
        let _ = server.drop_database(name).await;
    }
    server
        .create_database(name)
        .await
        .expect("test database should be creatable");

    let pool = PgPool::connect(&server.settings().url(name))
        .await
        .expect("embedded server should accept a connection");

    aureon_data::run_migrations(&pool)
        .await
        .expect("every migration should apply to a fresh database");

    Some(TestDatabase {
        pool,
        server: Some(server),
    })
}

/// Run `body` against a fresh database, or return early when none is available.
pub async fn with_database<F, Fut>(body: F)
where
    F: FnOnce(TestDatabase) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let Some(db) = database().await else {
        return;
    };
    body(db).await;
}

#[cfg(test)]
mod tests {
    use super::with_database_name;

    #[test]
    fn a_database_name_is_swapped_without_losing_the_rest_of_the_url() {
        assert_eq!(
            with_database_name("postgres://user:pw@localhost:5432/postgres", "fresh"),
            "postgres://user:pw@localhost:5432/fresh"
        );
        // Options such as `sslmode` live after the name and must survive.
        assert_eq!(
            with_database_name("postgres://u@host/postgres?sslmode=require", "fresh"),
            "postgres://u@host/fresh?sslmode=require"
        );
    }
}
