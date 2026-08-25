//! Postgres-backed crypto transaction history.
//!
//! Nothing computed is stored — see [`aureon_tax::store`] for why. These
//! tables hold the transactions, the method the books are kept on, prices the
//! user supplied for assets no feed covers, and the wallets being watched.
//!
//! The transaction document is JSONB with `occurred_at`, `kind`, `base_asset`
//! and `venue_id` lifted into columns, because the list view filters on those
//! and the year partition scans by timestamp.

use std::str::FromStr;

use async_trait::async_trait;
use aureon_tax::{
    store::{ManualPrice, StoreError, TaxStore, TransactionQuery, WatchedWallet},
    Asset, LedgerSettings, Method, Transaction,
};
use rust_decimal::Decimal;
use sqlx::{types::Json, PgPool, Row};
use uuid::Uuid;

type Result<T> = std::result::Result<T, StoreError>;

/// Crypto history stored in Postgres.
#[derive(Clone)]
pub struct PostgresTaxStore {
    pool: PgPool,
}

impl PostgresTaxStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn backend(error: sqlx::Error) -> StoreError {
    StoreError::Backend(error.to_string())
}

#[async_trait]
impl TaxStore for PostgresTaxStore {
    async fn all_transactions(&self, account_id: Uuid) -> Result<Vec<Transaction>> {
        // Oldest first: every figure is computed in time order.
        let rows = sqlx::query(
            "SELECT document FROM account_crypto_transactions \
             WHERE account_id = $1 ORDER BY occurred_at, id",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .map(|row| row.get::<Json<Transaction>, _>("document").0)
            .collect())
    }

    async fn list_transactions(
        &self,
        account_id: Uuid,
        query: &TransactionQuery,
    ) -> Result<Vec<Transaction>> {
        // The year filter has to use the account's own calendar, and the year
        // boundary in Tokyo is 15:00 UTC — so it is applied in Rust against
        // the same `TransactionQuery::keeps` the in-memory store uses. That
        // keeps the two from disagreeing about what a filter means, which is
        // worth more here than pushing the predicate into SQL.
        let timezone = self.settings(account_id).await?.timezone;

        let mut sql =
            String::from("SELECT document FROM account_crypto_transactions WHERE account_id = $1");
        // The cheap, unambiguous filters go to the database; they are exact
        // string matches and cut the rows read.
        if query.venue.is_some() {
            sql.push_str(" AND LOWER(venue_id) = LOWER($2)");
        }
        sql.push_str(" ORDER BY occurred_at DESC, id DESC");

        let mut statement = sqlx::query(&sql).bind(account_id);
        if let Some(venue) = &query.venue {
            statement = statement.bind(venue);
        }

        let rows = statement.fetch_all(&self.pool).await.map_err(backend)?;

        let filtered: Vec<Transaction> = rows
            .into_iter()
            .map(|row| row.get::<Json<Transaction>, _>("document").0)
            .filter(|transaction| query.keeps(transaction, &timezone))
            .collect();

        let offset = query.offset.unwrap_or(0);
        let limit = query.limit.unwrap_or(usize::MAX);
        Ok(filtered.into_iter().skip(offset).take(limit).collect())
    }

    async fn upsert(
        &self,
        account_id: Uuid,
        transactions: &[Transaction],
        from_import: bool,
    ) -> Result<usize> {
        if transactions.is_empty() {
            return Ok(0);
        }

        // One transaction: a partly-applied import would leave a history that
        // computes to a figure matching neither the old state nor the new.
        let mut tx = self.pool.begin().await.map_err(backend)?;
        let mut written = 0;

        for transaction in transactions {
            // `edited` is what protects a hand correction from a re-import.
            // The `WHERE NOT edited` on the conflict path is the whole
            // mechanism: without it, re-uploading an export silently undoes
            // every fix the user made.
            let sql = if from_import {
                "INSERT INTO account_crypto_transactions \
                     (account_id, id, occurred_at, kind, base_asset, venue_id, document, \
                      edited, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, FALSE, NOW(), NOW()) \
                 ON CONFLICT (account_id, id) DO UPDATE SET \
                     occurred_at = EXCLUDED.occurred_at, \
                     kind = EXCLUDED.kind, \
                     base_asset = EXCLUDED.base_asset, \
                     venue_id = EXCLUDED.venue_id, \
                     document = EXCLUDED.document, \
                     updated_at = NOW() \
                 WHERE account_crypto_transactions.edited = FALSE"
            } else {
                "INSERT INTO account_crypto_transactions \
                     (account_id, id, occurred_at, kind, base_asset, venue_id, document, \
                      edited, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, TRUE, NOW(), NOW()) \
                 ON CONFLICT (account_id, id) DO UPDATE SET \
                     occurred_at = EXCLUDED.occurred_at, \
                     kind = EXCLUDED.kind, \
                     base_asset = EXCLUDED.base_asset, \
                     venue_id = EXCLUDED.venue_id, \
                     document = EXCLUDED.document, \
                     edited = TRUE, \
                     updated_at = NOW()"
            };

            let result = sqlx::query(sql)
                .bind(account_id)
                .bind(&transaction.id)
                .bind(transaction.timestamp)
                .bind(transaction.kind.as_str())
                .bind(transaction.base_asset.as_str())
                .bind(&transaction.venue.id)
                .bind(Json(transaction))
                .execute(&mut *tx)
                .await
                .map_err(backend)?;

            written += result.rows_affected() as usize;
        }

        tx.commit().await.map_err(backend)?;
        Ok(written)
    }

    async fn delete(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let result = sqlx::query(
            "DELETE FROM account_crypto_transactions WHERE account_id = $1 AND id = $2",
        )
        .bind(account_id)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(result.rows_affected() > 0)
    }

    async fn delete_venue(&self, account_id: Uuid, venue_id: &str) -> Result<usize> {
        let result = sqlx::query(
            "DELETE FROM account_crypto_transactions \
             WHERE account_id = $1 AND LOWER(venue_id) = LOWER($2)",
        )
        .bind(account_id)
        .bind(venue_id)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(result.rows_affected() as usize)
    }

    async fn settings(&self, account_id: Uuid) -> Result<LedgerSettings> {
        let row = sqlx::query(
            "SELECT method, base_currency, timezone FROM account_tax_settings \
             WHERE account_id = $1",
        )
        .bind(account_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?;

        // No row means the account has not chosen, and the NTA's default
        // applies — not an error, and not an empty settings object.
        let Some(row) = row else {
            return Ok(LedgerSettings::default());
        };

        let method: String = row.get("method");
        Ok(LedgerSettings {
            method: match method.as_str() {
                "moving_average" => Method::MovingAverage,
                _ => Method::TotalAverage,
            },
            base_currency: row.get("base_currency"),
            timezone: row.get("timezone"),
        })
    }

    async fn save_settings(&self, account_id: Uuid, settings: &LedgerSettings) -> Result<()> {
        sqlx::query(
            "INSERT INTO account_tax_settings \
                 (account_id, method, base_currency, timezone, updated_at) \
             VALUES ($1, $2, $3, $4, NOW()) \
             ON CONFLICT (account_id) DO UPDATE SET \
                 method = EXCLUDED.method, \
                 base_currency = EXCLUDED.base_currency, \
                 timezone = EXCLUDED.timezone, \
                 updated_at = NOW()",
        )
        .bind(account_id)
        .bind(settings.method.as_str())
        .bind(&settings.base_currency)
        .bind(&settings.timezone)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(())
    }

    async fn manual_prices(&self, account_id: Uuid) -> Result<Vec<ManualPrice>> {
        let rows = sqlx::query(
            "SELECT asset, quote, price, note FROM account_manual_prices \
             WHERE account_id = $1 ORDER BY asset, quote",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let raw: String = row.get("price");
                // Stored as text rather than NUMERIC so the exact decimal a
                // user typed survives; a value that will not parse is skipped
                // rather than defaulted, because a wrong price is worse than a
                // missing one.
                let price = Decimal::from_str(&raw).ok()?;
                Some(ManualPrice {
                    asset: Asset::new(row.get::<String, _>("asset").as_str()),
                    quote: Asset::new(row.get::<String, _>("quote").as_str()),
                    price,
                    note: row.get("note"),
                })
            })
            .collect())
    }

    async fn set_manual_price(&self, account_id: Uuid, price: &ManualPrice) -> Result<()> {
        sqlx::query(
            "INSERT INTO account_manual_prices \
                 (account_id, asset, quote, price, note, updated_at) \
             VALUES ($1, $2, $3, $4, $5, NOW()) \
             ON CONFLICT (account_id, asset, quote) DO UPDATE SET \
                 price = EXCLUDED.price, note = EXCLUDED.note, updated_at = NOW()",
        )
        .bind(account_id)
        .bind(price.asset.as_str())
        .bind(price.quote.as_str())
        .bind(price.price.to_string())
        .bind(&price.note)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(())
    }

    async fn delete_manual_price(
        &self,
        account_id: Uuid,
        asset: &str,
        quote: &str,
    ) -> Result<bool> {
        let result = sqlx::query(
            "DELETE FROM account_manual_prices \
             WHERE account_id = $1 AND asset = $2 AND quote = $3",
        )
        .bind(account_id)
        // Normalised the same way the type does, so a lowercase argument finds
        // an uppercase row.
        .bind(Asset::new(asset).as_str())
        .bind(Asset::new(quote).as_str())
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(result.rows_affected() > 0)
    }

    async fn wallets(&self, account_id: Uuid) -> Result<Vec<WatchedWallet>> {
        let rows = sqlx::query(
            "SELECT chain, address, label, last_scanned_at, last_block \
             FROM account_wallets WHERE account_id = $1 ORDER BY chain, address",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .map(|row| WatchedWallet {
                chain: row.get("chain"),
                address: row.get("address"),
                label: row.get("label"),
                last_scanned_at: row.get("last_scanned_at"),
                last_block: row.get("last_block"),
            })
            .collect())
    }

    async fn add_wallet(&self, account_id: Uuid, wallet: &WatchedWallet) -> Result<()> {
        sqlx::query(
            "INSERT INTO account_wallets \
                 (account_id, chain, address, label, last_scanned_at, last_block) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (account_id, chain, address) DO UPDATE SET \
                 label = EXCLUDED.label, \
                 last_scanned_at = COALESCE(EXCLUDED.last_scanned_at, \
                                            account_wallets.last_scanned_at), \
                 last_block = COALESCE(EXCLUDED.last_block, account_wallets.last_block)",
        )
        .bind(account_id)
        // Already lowercased by `WatchedWallet::new`, and again here because
        // this is also reachable from a deserialized value.
        .bind(wallet.chain.to_lowercase())
        .bind(wallet.address.to_lowercase())
        .bind(&wallet.label)
        .bind(wallet.last_scanned_at)
        .bind(wallet.last_block)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(())
    }

    async fn remove_wallet(&self, account_id: Uuid, chain: &str, address: &str) -> Result<bool> {
        let result = sqlx::query(
            "DELETE FROM account_wallets \
             WHERE account_id = $1 AND chain = $2 AND address = $3",
        )
        .bind(account_id)
        .bind(chain.trim().to_lowercase())
        .bind(address.trim().to_lowercase())
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(result.rows_affected() > 0)
    }
}
