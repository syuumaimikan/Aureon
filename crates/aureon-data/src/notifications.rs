//! Postgres-backed alerts and push subscriptions.
//!
//! The inbox is what a notification refers to. If it did not survive a
//! restart, a user could be woken by a push, open the app, and find nothing —
//! which is worse than not being told at all.
//!
//! The alert document is stored as JSONB with `kind`, `severity`, `symbol`,
//! `read` and `raised_at` lifted into columns. Those five are what the unread
//! badge counts and what the cooldown check filters on, both of which run on
//! every scan of every watched instrument.

use async_trait::async_trait;
use aureon_account::{
    alerts::Alert, notifications::NotificationStore, AccountError, PushSubscription,
};
use chrono::{DateTime, Utc};
use sqlx::{types::Json, PgPool, Row};
use uuid::Uuid;

type Result<T> = std::result::Result<T, AccountError>;

/// Alerts and push subscriptions stored in Postgres.
#[derive(Clone)]
pub struct PostgresNotificationStore {
    pool: PgPool,
}

impl PostgresNotificationStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn storage(error: sqlx::Error) -> AccountError {
    AccountError::Storage(error.to_string())
}

#[async_trait]
impl NotificationStore for PostgresNotificationStore {
    async fn list_alerts(&self, account_id: Uuid, unread_only: bool) -> Result<Vec<Alert>> {
        // Two statements rather than a `read = $2 OR NOT $2` predicate, which
        // reads as a puzzle and plans worse.
        let rows = if unread_only {
            sqlx::query(
                "SELECT document FROM account_alerts \
                 WHERE account_id = $1 AND read = FALSE ORDER BY raised_at DESC",
            )
            .bind(account_id)
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                "SELECT document FROM account_alerts \
                 WHERE account_id = $1 ORDER BY raised_at DESC",
            )
            .bind(account_id)
            .fetch_all(&self.pool)
            .await
        }
        .map_err(storage)?;

        Ok(rows
            .into_iter()
            .map(|row| row.get::<Json<Alert>, _>("document").0)
            .collect())
    }

    async fn insert_alerts(&self, alerts: &[Alert]) -> Result<()> {
        if alerts.is_empty() {
            return Ok(());
        }

        // One transaction: a scan that raised three alerts should record all
        // three or none, so the inbox never shows a partial scan.
        let mut tx = self.pool.begin().await.map_err(storage)?;
        for alert in alerts {
            sqlx::query(
                "INSERT INTO account_alerts \
                     (id, account_id, kind, severity, symbol, read, raised_at, document) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
                 ON CONFLICT (id) DO NOTHING",
            )
            .bind(alert.id)
            .bind(alert.account_id)
            .bind(format!("{:?}", alert.kind).to_lowercase())
            .bind(format!("{:?}", alert.severity).to_lowercase())
            .bind(&alert.instrument.symbol)
            .bind(alert.read)
            .bind(alert.triggered_at)
            .bind(Json(alert))
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        }
        tx.commit().await.map_err(storage)?;
        Ok(())
    }

    async fn mark_read(&self, account_id: Uuid, alert_id: Uuid) -> Result<bool> {
        // The account is in the predicate, not checked afterwards: one user
        // must not be able to mark another's alert read by guessing an id.
        let result = sqlx::query(
            "UPDATE account_alerts \
             SET read = TRUE, document = jsonb_set(document, '{read}', 'true') \
             WHERE account_id = $1 AND id = $2",
        )
        .bind(account_id)
        .bind(alert_id)
        .execute(&self.pool)
        .await
        .map_err(storage)?;

        Ok(result.rows_affected() > 0)
    }

    async fn mark_all_read(&self, account_id: Uuid) -> Result<usize> {
        let result = sqlx::query(
            "UPDATE account_alerts \
             SET read = TRUE, document = jsonb_set(document, '{read}', 'true') \
             WHERE account_id = $1 AND read = FALSE",
        )
        .bind(account_id)
        .execute(&self.pool)
        .await
        .map_err(storage)?;

        Ok(result.rows_affected() as usize)
    }

    async fn recent_for(
        &self,
        account_id: Uuid,
        symbol: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<Alert>> {
        let rows = sqlx::query(
            "SELECT document FROM account_alerts \
             WHERE account_id = $1 AND UPPER(symbol) = UPPER($2) AND raised_at >= $3 \
             ORDER BY raised_at DESC",
        )
        .bind(account_id)
        .bind(symbol)
        .bind(since)
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;

        Ok(rows
            .into_iter()
            .map(|row| row.get::<Json<Alert>, _>("document").0)
            .collect())
    }

    async fn list_subscriptions(&self, account_id: Uuid) -> Result<Vec<PushSubscription>> {
        let rows = sqlx::query(
            "SELECT id, account_id, endpoint, p256dh, auth, device_label, created_at, \
                    last_sent_at \
             FROM account_push_subscriptions WHERE account_id = $1 ORDER BY created_at",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;

        Ok(rows
            .into_iter()
            .map(|row| PushSubscription {
                id: row.get("id"),
                account_id: row.get("account_id"),
                endpoint: row.get("endpoint"),
                p256dh: row.get("p256dh"),
                auth: row.get("auth"),
                device_label: row.get("device_label"),
                created_at: row.get("created_at"),
                last_sent_at: row.get("last_sent_at"),
            })
            .collect())
    }

    async fn upsert_subscription(&self, subscription: &PushSubscription) -> Result<()> {
        // Conflict on the endpoint, not the id: a browser hands back the same
        // endpoint on every page load with a fresh id each time, so keying on
        // the id would grow a row per visit and send a notification per row.
        //
        // `account_id` is updated too, so a shared device that changes hands
        // stops notifying the previous user.
        sqlx::query(
            "INSERT INTO account_push_subscriptions \
                 (id, account_id, endpoint, p256dh, auth, device_label, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (endpoint) DO UPDATE SET \
                 account_id = EXCLUDED.account_id, \
                 p256dh = EXCLUDED.p256dh, \
                 auth = EXCLUDED.auth, \
                 device_label = EXCLUDED.device_label",
        )
        .bind(subscription.id)
        .bind(subscription.account_id)
        .bind(&subscription.endpoint)
        .bind(&subscription.p256dh)
        .bind(&subscription.auth)
        .bind(&subscription.device_label)
        .bind(subscription.created_at)
        .execute(&self.pool)
        .await
        .map_err(storage)?;

        Ok(())
    }

    async fn delete_subscription(&self, endpoint: &str) -> Result<bool> {
        let result = sqlx::query("DELETE FROM account_push_subscriptions WHERE endpoint = $1")
            .bind(endpoint)
            .execute(&self.pool)
            .await
            .map_err(storage)?;

        Ok(result.rows_affected() > 0)
    }

    async fn touch_subscription(&self, endpoint: &str, at: DateTime<Utc>) -> Result<()> {
        // No error when the row is gone: a subscription can be deleted between
        // a send starting and finishing, and failing the send loop over that
        // would be worse than doing nothing.
        sqlx::query("UPDATE account_push_subscriptions SET last_sent_at = $2 WHERE endpoint = $1")
            .bind(endpoint)
            .bind(at)
            .execute(&self.pool)
            .await
            .map_err(storage)?;

        Ok(())
    }
}
