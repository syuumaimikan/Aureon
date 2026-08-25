//! Postgres-backed accounts and sessions.
//!
//! This is what makes a phone and a desktop keep seeing the same lists across
//! a server restart. Without it, accounts live only in memory and every
//! deployment silently signs everyone out.
//!
//! Favourites, the watchlist, and settings are stored as JSONB. They are
//! always read with the account, are never queried across users, and change
//! shape as the product does — normalising them would buy nothing and cost a
//! migration per field.

use async_trait::async_trait;
use aureon_account::{
    Account, AccountError, AccountSettings, AccountStore, InstrumentRef, PasswordHashString,
    Session,
};
use chrono::{DateTime, Utc};
use sqlx::{types::Json, FromRow, PgPool};
use uuid::Uuid;

/// An account row.
#[derive(Debug, FromRow)]
struct AccountRow {
    id: Uuid,
    email: String,
    display_name: String,
    password_hash: String,
    settings: Json<AccountSettings>,
    favorites: Json<Vec<InstrumentRef>>,
    ai_watchlist: Json<Vec<InstrumentRef>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<AccountRow> for Account {
    fn from(row: AccountRow) -> Self {
        Account {
            id: row.id,
            email: row.email,
            display_name: row.display_name,
            // Read back explicitly, because `Account`'s serde skips this field
            // and would otherwise leave it empty and unusable.
            password_hash: PasswordHashString::from_stored(row.password_hash),
            created_at: row.created_at,
            updated_at: row.updated_at,
            settings: row.settings.0,
            favorites: row.favorites.0,
            ai_watchlist: row.ai_watchlist.0,
        }
    }
}

#[derive(Debug, FromRow)]
struct SessionRow {
    id: Uuid,
    account_id: Uuid,
    token_digest: String,
    device_label: String,
    created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

impl From<SessionRow> for Session {
    fn from(row: SessionRow) -> Self {
        Session {
            id: row.id,
            account_id: row.account_id,
            token_digest: row.token_digest,
            device_label: row.device_label,
            created_at: row.created_at,
            last_seen_at: row.last_seen_at,
            expires_at: row.expires_at,
        }
    }
}

/// Accounts stored in Postgres.
#[derive(Clone)]
pub struct PostgresAccountStore {
    pool: PgPool,
}

impl PostgresAccountStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// Map a database failure into an account error.
///
/// A unique-violation on the email index becomes `EmailTaken` rather than a
/// storage error, so a race between two registrations produces the same
/// message as the up-front check.
fn map_error(error: sqlx::Error) -> AccountError {
    if let sqlx::Error::Database(ref db) = error {
        if db.constraint() == Some("accounts_email_key") {
            return AccountError::EmailTaken;
        }
    }
    AccountError::Storage(error.to_string())
}

#[async_trait]
impl AccountStore for PostgresAccountStore {
    async fn find_by_email(&self, email: &str) -> Result<Option<Account>, AccountError> {
        let row = sqlx::query_as::<_, AccountRow>(
            "SELECT id, email, display_name, password_hash, settings, favorites, \
             ai_watchlist, created_at, updated_at FROM accounts WHERE email = $1",
        )
        .bind(email.to_lowercase())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;

        Ok(row.map(Account::from))
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Account>, AccountError> {
        let row = sqlx::query_as::<_, AccountRow>(
            "SELECT id, email, display_name, password_hash, settings, favorites, \
             ai_watchlist, created_at, updated_at FROM accounts WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;

        Ok(row.map(Account::from))
    }

    async fn insert_account(&self, account: &Account) -> Result<(), AccountError> {
        sqlx::query(
            "INSERT INTO accounts (id, email, display_name, password_hash, settings, \
             favorites, ai_watchlist, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(account.id)
        .bind(&account.email)
        .bind(&account.display_name)
        .bind(account.password_hash.as_str())
        .bind(Json(&account.settings))
        .bind(Json(&account.favorites))
        .bind(Json(&account.ai_watchlist))
        .bind(account.created_at)
        .bind(account.updated_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;

        Ok(())
    }

    async fn update_account(&self, account: &Account) -> Result<(), AccountError> {
        // The password hash is written too, so a change lands here rather than
        // needing its own path.
        let result = sqlx::query(
            "UPDATE accounts SET display_name = $2, password_hash = $3, settings = $4, \
             favorites = $5, ai_watchlist = $6, updated_at = $7 WHERE id = $1",
        )
        .bind(account.id)
        .bind(&account.display_name)
        .bind(account.password_hash.as_str())
        .bind(Json(&account.settings))
        .bind(Json(&account.favorites))
        .bind(Json(&account.ai_watchlist))
        .bind(account.updated_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;

        if result.rows_affected() == 0 {
            return Err(AccountError::NotFound);
        }
        Ok(())
    }

    async fn insert_session(&self, session: &Session) -> Result<(), AccountError> {
        sqlx::query(
            "INSERT INTO account_sessions (id, account_id, token_digest, device_label, \
             created_at, last_seen_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(session.id)
        .bind(session.account_id)
        .bind(&session.token_digest)
        .bind(&session.device_label)
        .bind(session.created_at)
        .bind(session.last_seen_at)
        .bind(session.expires_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;

        Ok(())
    }

    async fn find_session_by_digest(
        &self,
        digest: &str,
    ) -> Result<Option<Session>, AccountError> {
        let row = sqlx::query_as::<_, SessionRow>(
            "SELECT id, account_id, token_digest, device_label, created_at, last_seen_at, \
             expires_at FROM account_sessions WHERE token_digest = $1",
        )
        .bind(digest)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;

        Ok(row.map(Session::from))
    }

    async fn update_session(&self, session: &Session) -> Result<(), AccountError> {
        sqlx::query(
            "UPDATE account_sessions SET last_seen_at = $2, expires_at = $3 WHERE id = $1",
        )
        .bind(session.id)
        .bind(session.last_seen_at)
        .bind(session.expires_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;

        Ok(())
    }

    async fn delete_session(&self, id: Uuid) -> Result<bool, AccountError> {
        let result = sqlx::query("DELETE FROM account_sessions WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(map_error)?;

        Ok(result.rows_affected() > 0)
    }

    async fn sessions_for_account(
        &self,
        account_id: Uuid,
    ) -> Result<Vec<Session>, AccountError> {
        let rows = sqlx::query_as::<_, SessionRow>(
            "SELECT id, account_id, token_digest, device_label, created_at, last_seen_at, \
             expires_at FROM account_sessions WHERE account_id = $1 ORDER BY last_seen_at DESC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;

        Ok(rows.into_iter().map(Session::from).collect())
    }

    async fn delete_sessions_for_account(
        &self,
        account_id: Uuid,
    ) -> Result<usize, AccountError> {
        let result = sqlx::query("DELETE FROM account_sessions WHERE account_id = $1")
            .bind(account_id)
            .execute(&self.pool)
            .await
            .map_err(map_error)?;

        Ok(result.rows_affected() as usize)
    }
}
