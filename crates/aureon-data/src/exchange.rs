//! Postgres-backed exchange credentials.
//!
//! Only ciphertext arrives here — sealing happens in the API layer, so a
//! database dump on its own yields nothing usable. See the `0011` migration
//! for the table.

use async_trait::async_trait;
use aureon_exchange::store::{CredentialStore, StoreError, StoredCredential};
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

type Result<T> = std::result::Result<T, StoreError>;

#[derive(Clone)]
pub struct PostgresCredentialStore {
    pool: PgPool,
}

impl PostgresCredentialStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn backend(error: sqlx::Error) -> StoreError {
    StoreError::Backend(error.to_string())
}

fn read(row: &sqlx::postgres::PgRow) -> StoredCredential {
    StoredCredential {
        exchange: row.get("exchange"),
        label: row.get("label"),
        sealed_key: row.get("sealed_key"),
        sealed_secret: row.get("sealed_secret"),
        sealed_passphrase: row.get("sealed_passphrase"),
        key_preview: row.get("key_preview"),
        fingerprint: row.get("fingerprint"),
        permissions: row.get("permissions"),
        last_synced_at: row.get("last_synced_at"),
        created_at: row.get("created_at"),
    }
}

const COLUMNS: &str = "exchange, label, sealed_key, sealed_secret, sealed_passphrase, \
                       key_preview, fingerprint, permissions, last_synced_at, created_at";

#[async_trait]
impl CredentialStore for PostgresCredentialStore {
    async fn list(&self, account_id: Uuid) -> Result<Vec<StoredCredential>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM account_exchange_keys \
             WHERE account_id = $1 ORDER BY exchange, label"
        ))
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows.iter().map(read).collect())
    }

    async fn get(&self, account_id: Uuid, exchange: &str, label: &str) -> Result<StoredCredential> {
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM account_exchange_keys \
             WHERE account_id = $1 AND exchange = $2 AND label = $3"
        ))
        .bind(account_id)
        .bind(exchange)
        .bind(label)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?
        .ok_or(StoreError::NotFound)?;

        Ok(read(&row))
    }

    async fn insert(&self, account_id: Uuid, credential: StoredCredential) -> Result<()> {
        // Checked first so the error can name the existing connection. The
        // unique index is still the thing that guarantees it under a race.
        if let Some(row) = sqlx::query(
            "SELECT label FROM account_exchange_keys WHERE account_id = $1 AND fingerprint = $2",
        )
        .bind(account_id)
        .bind(&credential.fingerprint)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?
        {
            return Err(StoreError::Duplicate(row.get("label")));
        }

        sqlx::query(
            "INSERT INTO account_exchange_keys \
             (account_id, exchange, label, sealed_key, sealed_secret, sealed_passphrase, \
              key_preview, fingerprint, permissions, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(account_id)
        .bind(&credential.exchange)
        .bind(&credential.label)
        .bind(&credential.sealed_key)
        .bind(&credential.sealed_secret)
        .bind(&credential.sealed_passphrase)
        .bind(&credential.key_preview)
        .bind(&credential.fingerprint)
        .bind(&credential.permissions)
        .bind(credential.created_at)
        .execute(&self.pool)
        .await
        .map_err(|error| {
            if let sqlx::Error::Database(ref inner) = error {
                if inner.is_unique_violation() {
                    return StoreError::Duplicate(credential.label.clone());
                }
            }
            backend(error)
        })?;

        Ok(())
    }

    async fn remove(&self, account_id: Uuid, exchange: &str, label: &str) -> Result<()> {
        let done = sqlx::query(
            "DELETE FROM account_exchange_keys \
             WHERE account_id = $1 AND exchange = $2 AND label = $3",
        )
        .bind(account_id)
        .bind(exchange)
        .bind(label)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        if done.rows_affected() == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    async fn mark_synced(
        &self,
        account_id: Uuid,
        exchange: &str,
        label: &str,
        through: DateTime<Utc>,
    ) -> Result<()> {
        let done = sqlx::query(
            "UPDATE account_exchange_keys SET last_synced_at = $4 \
             WHERE account_id = $1 AND exchange = $2 AND label = $3",
        )
        .bind(account_id)
        .bind(exchange)
        .bind(label)
        .bind(through)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        if done.rows_affected() == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }
}
