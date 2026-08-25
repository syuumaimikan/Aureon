//! Integration tests against a real PostgreSQL server.
//!
//! These exist because the account store's SQL cannot be checked by the
//! compiler. `sqlx::query` builds strings; a wrong column name, a missing
//! migration, or a JSONB round-trip that loses a field all type-check
//! perfectly and fail at runtime.
//!
//! A real server is downloaded and started for the run, so this is
//! reproducible on a fresh machine and in CI rather than depending on someone
//! having Postgres installed. The download is cached after the first run.
//!
//! Set `AUREON_TEST_DATABASE_URL` to point at an existing server instead —
//! CI does, using a service container. Either way each test gets its own
//! database, so they can run in parallel and none of them inherits another's
//! tables.

use std::sync::Arc;

use aureon_account::{
    hash_password, Account, AccountService, AccountStore, InstrumentRef, Session,
};
use aureon_data::PostgresAccountStore;
use sqlx::PgPool;
use uuid::Uuid;

const PASSWORD: &str = "the quiet ferry at dawn";

/// A running database plus the pool connected to it.
///
/// The server handle must outlive the pool: dropping it stops Postgres, and a
/// pool against a stopped server produces confusing connection errors rather
/// than a clear failure.
struct TestDatabase {
    pool: PgPool,
    #[allow(dead_code)]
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
fn with_database_name(url: &str, name: &str) -> String {
    let (prefix, rest) = match url.rsplit_once('/') {
        Some(parts) => parts,
        None => return url.to_string(),
    };
    match rest.split_once('?') {
        Some((_, query)) => format!("{prefix}/{name}?{query}"),
        None => format!("{prefix}/{name}"),
    }
}

async fn database() -> Option<TestDatabase> {
    // An externally-provided server wins, so CI can use a service container.
    if let Ok(url) = std::env::var("AUREON_TEST_DATABASE_URL") {
        let admin = PgPool::connect(&url)
            .await
            .expect("AUREON_TEST_DATABASE_URL should be reachable");

        // Each test gets its own database on that server. Sharing one would
        // make `every_migration_applies_to_a_fresh_database` a lie -- the
        // second test to run would find the tables already there -- and would
        // let tests running in parallel see each other's rows.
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
        // archives come from Maven Central -- which matters because the
        // GitHub releases API is rate limited per IP and returns 403 long
        // before any download starts.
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

/// Run `body` against a fresh database, or skip when one cannot be started.
macro_rules! with_database {
    (|$db:ident| $body:block) => {{
        let Some($db) = database().await else {
            return;
        };
        $body
    }};
}

fn account(email: &str) -> Account {
    Account::new(email, "Test Person", hash_password(PASSWORD).unwrap()).unwrap()
}

// ------------------------------------------------------------- migrations

#[tokio::test]
async fn every_migration_applies_to_a_fresh_database() {
    with_database!(|db| {
        // Reaching here means `run_migrations` succeeded. Confirm the tables
        // this crate depends on actually exist rather than trusting that.
        for table in ["accounts", "account_sessions"] {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
                 WHERE table_schema = 'public' AND table_name = $1)",
            )
            .bind(table)
            .fetch_one(&db.pool)
            .await
            .expect("information_schema should be queryable");

            assert!(exists, "migration did not create {table}");
        }
    });
}

#[tokio::test]
async fn migrations_are_idempotent() {
    with_database!(|db| {
        // Running them twice must not fail: a redeploy re-runs them.
        aureon_data::run_migrations(&db.pool)
            .await
            .expect("re-running migrations should be safe");
    });
}

// ------------------------------------------------------------- account CRUD

#[tokio::test]
async fn an_account_round_trips_through_postgres() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let mut original = account("round@example.com");
        original
            .add_favorite(InstrumentRef::new("7203", "stock", Some("TSE")))
            .unwrap();
        original
            .add_to_watchlist(InstrumentRef::new("BTCUSD", "crypto", None))
            .unwrap();
        original.settings.language = "ja".to_string();
        original.settings.ai_watchlist_limit = 12;

        store.insert_account(&original).await.expect("insert");

        let loaded = store
            .find_by_id(original.id)
            .await
            .expect("query")
            .expect("account should be found");

        assert_eq!(loaded.email, original.email);
        assert_eq!(loaded.display_name, original.display_name);
        // The JSONB columns must survive intact, fields and all.
        assert_eq!(loaded.settings.language, "ja");
        assert_eq!(loaded.settings.ai_watchlist_limit, 12);
        assert_eq!(loaded.favorites.len(), 1);
        assert_eq!(loaded.favorites[0].symbol, "7203");
        assert_eq!(loaded.favorites[0].exchange.as_deref(), Some("TSE"));
        assert_eq!(loaded.ai_watchlist[0].symbol, "BTCUSD");
    });
}

#[tokio::test]
async fn the_password_digest_survives_the_round_trip() {
    // Account's serde skips this field. If the store did not read it back
    // explicitly, every loaded account would have an empty, unusable hash and
    // nobody could sign in after a restart.
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let original = account("digest@example.com");
        store.insert_account(&original).await.unwrap();

        let loaded = store
            .find_by_id(original.id)
            .await
            .unwrap()
            .expect("account should be found");

        assert!(loaded.password_hash.is_usable(), "digest came back empty");
        assert_eq!(
            loaded.password_hash.as_str(),
            original.password_hash.as_str()
        );
        assert!(aureon_account::verify_password(PASSWORD, &loaded.password_hash).unwrap());
    });
}

#[tokio::test]
async fn an_account_is_findable_by_email_case_insensitively() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let original = account("Mixed@Example.COM");
        store.insert_account(&original).await.unwrap();

        // `Account::new` lowercases; the lookup must match regardless of what
        // the caller passes.
        for candidate in ["mixed@example.com", "MIXED@EXAMPLE.COM"] {
            assert!(
                store.find_by_email(candidate).await.unwrap().is_some(),
                "lookup failed for {candidate}"
            );
        }
    });
}

#[tokio::test]
async fn a_duplicate_email_is_rejected_by_the_database() {
    // The service checks first, but two concurrent registrations can both
    // pass that check. The unique index is what actually prevents it, and the
    // error must arrive as EmailTaken rather than a raw storage failure.
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        store
            .insert_account(&account("dup@example.com"))
            .await
            .unwrap();

        let error = store
            .insert_account(&account("dup@example.com"))
            .await
            .expect_err("the unique index should reject this");

        assert!(
            matches!(error, aureon_account::AccountError::EmailTaken),
            "got {error:?}"
        );
    });
}

#[tokio::test]
async fn updating_an_account_persists_its_lists() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let mut original = account("update@example.com");
        store.insert_account(&original).await.unwrap();

        original
            .add_favorite(InstrumentRef::new("AAPL", "stock", Some("NASDAQ")))
            .unwrap();
        original.display_name = "Renamed".to_string();
        store.update_account(&original).await.unwrap();

        let loaded = store.find_by_id(original.id).await.unwrap().unwrap();
        assert_eq!(loaded.display_name, "Renamed");
        assert_eq!(loaded.favorites.len(), 1);
    });
}

#[tokio::test]
async fn updating_a_missing_account_is_not_found() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let ghost = account("ghost@example.com");

        assert!(matches!(
            store.update_account(&ghost).await,
            Err(aureon_account::AccountError::NotFound)
        ));
    });
}

// ------------------------------------------------------------------ sessions

#[tokio::test]
async fn a_session_round_trips_and_is_findable_by_digest() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let owner = account("session@example.com");
        store.insert_account(&owner).await.unwrap();

        let session = Session::new(owner.id, "digest-abc".to_string(), "Pixel 8", 30);
        store.insert_session(&session).await.unwrap();

        let found = store
            .find_session_by_digest("digest-abc")
            .await
            .unwrap()
            .expect("session should be found by digest");

        assert_eq!(found.id, session.id);
        assert_eq!(found.account_id, owner.id);
        assert_eq!(found.device_label, "Pixel 8");
    });
}

#[tokio::test]
async fn touching_a_session_persists_the_new_expiry() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let owner = account("touch@example.com");
        store.insert_account(&owner).await.unwrap();

        let mut session = Session::new(owner.id, "digest-touch".to_string(), "PC", 30);
        store.insert_session(&session).await.unwrap();
        let original_expiry = session.expires_at;

        session.touch(chrono::Utc::now() + chrono::Duration::days(5), 30);
        store.update_session(&session).await.unwrap();

        let loaded = store
            .find_session_by_digest("digest-touch")
            .await
            .unwrap()
            .unwrap();
        assert!(
            loaded.expires_at > original_expiry,
            "the slid expiry was not persisted"
        );
    });
}

#[tokio::test]
async fn deleting_an_account_removes_its_sessions() {
    // The foreign key cascades. Without it, a deleted account would leave
    // sessions that authenticate against nothing.
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let owner = account("cascade@example.com");
        store.insert_account(&owner).await.unwrap();
        store
            .insert_session(&Session::new(
                owner.id,
                "digest-cascade".to_string(),
                "PC",
                30,
            ))
            .await
            .unwrap();

        sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(owner.id)
            .execute(&db.pool)
            .await
            .unwrap();

        assert!(store
            .find_session_by_digest("digest-cascade")
            .await
            .unwrap()
            .is_none());
    });
}

#[tokio::test]
async fn sessions_are_listed_newest_first_and_scoped_to_their_account() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let mine = account("mine@example.com");
        let theirs = account("theirs@example.com");
        store.insert_account(&mine).await.unwrap();
        store.insert_account(&theirs).await.unwrap();

        let mut older = Session::new(mine.id, "d-old".to_string(), "Old", 30);
        older.last_seen_at = chrono::Utc::now() - chrono::Duration::days(2);
        store.insert_session(&older).await.unwrap();
        store
            .insert_session(&Session::new(mine.id, "d-new".to_string(), "New", 30))
            .await
            .unwrap();
        store
            .insert_session(&Session::new(theirs.id, "d-other".to_string(), "Other", 30))
            .await
            .unwrap();

        let listed = store.sessions_for_account(mine.id).await.unwrap();

        assert_eq!(listed.len(), 2, "another account's session leaked in");
        assert_eq!(listed[0].device_label, "New", "not ordered newest first");
    });
}

#[tokio::test]
async fn revoking_every_session_leaves_other_accounts_alone() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        let mine = account("bulk-mine@example.com");
        let theirs = account("bulk-theirs@example.com");
        store.insert_account(&mine).await.unwrap();
        store.insert_account(&theirs).await.unwrap();
        store
            .insert_session(&Session::new(mine.id, "b1".to_string(), "A", 30))
            .await
            .unwrap();
        store
            .insert_session(&Session::new(mine.id, "b2".to_string(), "B", 30))
            .await
            .unwrap();
        store
            .insert_session(&Session::new(theirs.id, "b3".to_string(), "C", 30))
            .await
            .unwrap();

        let removed = store.delete_sessions_for_account(mine.id).await.unwrap();

        assert_eq!(removed, 2);
        assert!(store
            .sessions_for_account(mine.id)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            store.sessions_for_account(theirs.id).await.unwrap().len(),
            1
        );
    });
}

#[tokio::test]
async fn deleting_a_missing_session_reports_false() {
    with_database!(|db| {
        let store = PostgresAccountStore::new(db.pool.clone());
        assert!(!store.delete_session(Uuid::new_v4()).await.unwrap());
    });
}

// ---------------------------------------------------- the whole flow, on PG

#[tokio::test]
async fn the_full_sign_in_flow_works_against_postgres() {
    // The point of persistence: register, sign in from a second device, and
    // have both see the same lists -- with the data in a real database rather
    // than a process's memory.
    with_database!(|db| {
        let service = AccountService::new(Arc::new(PostgresAccountStore::new(db.pool.clone())));

        let desktop = service
            .register("flow@example.com", "Flow", PASSWORD, "Desktop")
            .await
            .expect("registration should succeed");

        service
            .add_favorite(
                desktop.account.id,
                InstrumentRef::new("6758", "stock", Some("TSE")),
            )
            .await
            .unwrap();

        let phone = service
            .sign_in("flow@example.com", PASSWORD, "Pixel 8")
            .await
            .expect("sign-in should succeed");

        let (seen, _) = service
            .authenticate(&phone.token)
            .await
            .expect("the phone's token should authenticate");
        assert_eq!(seen.favorites.len(), 1);
        assert_eq!(seen.favorites[0].symbol, "6758");

        // Revoking one device leaves the other working.
        assert!(service
            .revoke_session(desktop.account.id, phone.session.id)
            .await
            .unwrap());
        assert!(service.authenticate(&phone.token).await.is_err());
        assert!(service.authenticate(&desktop.token).await.is_ok());
    });
}

#[tokio::test]
async fn a_password_change_persists_and_ends_other_sessions() {
    with_database!(|db| {
        let service = AccountService::new(Arc::new(PostgresAccountStore::new(db.pool.clone())));

        let desktop = service
            .register("pw@example.com", "PW", PASSWORD, "Desktop")
            .await
            .unwrap();
        let phone = service
            .sign_in("pw@example.com", PASSWORD, "Phone")
            .await
            .unwrap();

        let fresh = service
            .change_password(
                desktop.account.id,
                PASSWORD,
                "a different long passphrase",
                "Desktop",
            )
            .await
            .expect("password change should succeed");

        assert!(service.authenticate(&desktop.token).await.is_err());
        assert!(service.authenticate(&phone.token).await.is_err());
        assert!(service.authenticate(&fresh.token).await.is_ok());

        // The new digest must be what is in the database, not just in memory.
        assert!(service
            .sign_in("pw@example.com", "a different long passphrase", "Later")
            .await
            .is_ok());
        assert!(service
            .sign_in("pw@example.com", PASSWORD, "Later")
            .await
            .is_err());
    });
}

#[tokio::test]
async fn settings_changes_persist() {
    with_database!(|db| {
        let service = AccountService::new(Arc::new(PostgresAccountStore::new(db.pool.clone())));
        let signed_in = service
            .register("settings@example.com", "S", PASSWORD, "PC")
            .await
            .unwrap();

        for symbol in ["AAPL", "MSFT", "NVDA"] {
            service
                .add_to_watchlist(
                    signed_in.account.id,
                    InstrumentRef::new(symbol, "stock", None),
                )
                .await
                .unwrap();
        }

        let mut settings = signed_in.account.settings.clone();
        settings.ai_watchlist_limit = 1;
        settings.language = "ja".to_string();
        let (_, dropped) = service
            .update_settings(signed_in.account.id, settings)
            .await
            .unwrap();
        assert_eq!(dropped.len(), 2);

        // Read it back through a fresh authentication, so the assertion is
        // about the database rather than an in-memory copy.
        let (reloaded, _) = service.authenticate(&signed_in.token).await.unwrap();
        assert_eq!(reloaded.settings.language, "ja");
        assert_eq!(reloaded.settings.ai_watchlist_limit, 1);
        assert_eq!(reloaded.ai_watchlist.len(), 1);
    });
}

// ------------------------------------------------------------------ helpers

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
