//! Postgres-backed real holdings and dividends.
//!
//! See the `0013` migration for why these are separate tables from the paper
//! account: one is a simulation the platform made, the other is a claim about
//! the outside world it was told.

use async_trait::async_trait;
use aureon_portfolio::{
    holdings::{Dividend, Holding, HoldingSource},
    store::{HoldingStore, StoreError},
};
use sqlx::{PgPool, Row};
use uuid::Uuid;

type Result<T> = std::result::Result<T, StoreError>;

#[derive(Clone)]
pub struct PostgresHoldingStore {
    pool: PgPool,
}

impl PostgresHoldingStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn backend(error: sqlx::Error) -> StoreError {
    StoreError::Backend(error.to_string())
}

#[async_trait]
impl HoldingStore for PostgresHoldingStore {
    async fn holdings(&self, account_id: Uuid) -> Result<Vec<Holding>> {
        let rows = sqlx::query(
            "SELECT id, symbol, asset_class, exchange, quantity, average_price, currency, \
                    acquired_at, source, note, updated_at \
             FROM account_holdings WHERE account_id = $1 ORDER BY acquired_at DESC, symbol",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .map(|row| Holding {
                id: row.get("id"),
                symbol: row.get("symbol"),
                asset_class: row.get("asset_class"),
                exchange: row.get("exchange"),
                quantity: row.get("quantity"),
                average_price: row.get("average_price"),
                currency: row.get("currency"),
                acquired_at: row.get("acquired_at"),
                // An unreadable source falls back to `Manual`, the cautious
                // reading: a figure nobody can vouch for is one the user
                // typed, not one a broker confirmed.
                source: row
                    .get::<String, _>("source")
                    .parse()
                    .unwrap_or(HoldingSource::Manual),
                note: row.get("note"),
                updated_at: row.get("updated_at"),
            })
            .collect())
    }

    async fn save_holding(&self, account_id: Uuid, holding: &Holding) -> Result<()> {
        sqlx::query(
            "INSERT INTO account_holdings \
             (account_id, id, symbol, asset_class, exchange, quantity, average_price, \
              currency, acquired_at, source, note, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, NOW()) \
             ON CONFLICT (account_id, id) DO UPDATE SET \
               symbol = EXCLUDED.symbol, \
               asset_class = EXCLUDED.asset_class, \
               exchange = EXCLUDED.exchange, \
               quantity = EXCLUDED.quantity, \
               average_price = EXCLUDED.average_price, \
               currency = EXCLUDED.currency, \
               acquired_at = EXCLUDED.acquired_at, \
               source = EXCLUDED.source, \
               note = EXCLUDED.note, \
               updated_at = NOW()",
        )
        .bind(account_id)
        .bind(&holding.id)
        .bind(&holding.symbol)
        .bind(&holding.asset_class)
        .bind(&holding.exchange)
        .bind(holding.quantity)
        .bind(holding.average_price)
        .bind(&holding.currency)
        .bind(holding.acquired_at)
        .bind(holding.source.as_str())
        .bind(&holding.note)
        .execute(&self.pool)
        .await
        .map_err(backend)?;
        Ok(())
    }

    async fn delete_holding(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let done = sqlx::query("DELETE FROM account_holdings WHERE account_id = $1 AND id = $2")
            .bind(account_id)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(backend)?;
        Ok(done.rows_affected() > 0)
    }

    async fn dividends(&self, account_id: Uuid) -> Result<Vec<Dividend>> {
        let rows = sqlx::query(
            "SELECT id, symbol, amount, tax_withheld, currency, paid_at, note \
             FROM account_dividends WHERE account_id = $1 ORDER BY paid_at DESC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .map(|row| Dividend {
                id: row.get("id"),
                symbol: row.get("symbol"),
                amount: row.get("amount"),
                tax_withheld: row.get("tax_withheld"),
                currency: row.get("currency"),
                paid_at: row.get("paid_at"),
                note: row.get("note"),
            })
            .collect())
    }

    async fn save_dividend(&self, account_id: Uuid, dividend: &Dividend) -> Result<()> {
        sqlx::query(
            "INSERT INTO account_dividends \
             (account_id, id, symbol, amount, tax_withheld, currency, paid_at, note) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (account_id, id) DO UPDATE SET \
               symbol = EXCLUDED.symbol, \
               amount = EXCLUDED.amount, \
               tax_withheld = EXCLUDED.tax_withheld, \
               currency = EXCLUDED.currency, \
               paid_at = EXCLUDED.paid_at, \
               note = EXCLUDED.note",
        )
        .bind(account_id)
        .bind(&dividend.id)
        .bind(&dividend.symbol)
        .bind(dividend.amount)
        .bind(dividend.tax_withheld)
        .bind(&dividend.currency)
        .bind(dividend.paid_at)
        .bind(&dividend.note)
        .execute(&self.pool)
        .await
        .map_err(backend)?;
        Ok(())
    }

    async fn delete_dividend(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let done = sqlx::query("DELETE FROM account_dividends WHERE account_id = $1 AND id = $2")
            .bind(account_id)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(backend)?;
        Ok(done.rows_affected() > 0)
    }
}
