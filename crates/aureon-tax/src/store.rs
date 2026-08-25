//! Where an account's crypto history lives.
//!
//! The trait is here rather than in the storage crate so the tax engine does
//! not depend on a database, and so the whole flow — import, edit, compute —
//! can be tested without one.
//!
//! **Nothing computed is stored.** A realised gain depends on the cost-basis
//! method, which a user can change, and a cached figure computed under the
//! other method is worse than no figure: it looks authoritative and is wrong.
//! So the store holds transactions and settings, and every figure is derived
//! on read.

use std::collections::HashMap;
use std::sync::RwLock;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ledger::LedgerSettings;
use crate::transaction::{Asset, Transaction};

/// Why a store operation failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("no transaction with id {0}")]
    NotFound(String),
    #[error("storage failed: {0}")]
    Backend(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// A price the user supplied for an asset no feed covers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManualPrice {
    pub asset: Asset,
    pub quote: Asset,
    pub price: Decimal,
    /// Why this figure — an appraisal, a last traded price, a guess.
    #[serde(default)]
    pub note: String,
}

/// A wallet address being watched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchedWallet {
    pub chain: String,
    /// Lowercased, so one address does not become two wallets.
    pub address: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_scanned_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_block: Option<i64>,
}

impl WatchedWallet {
    pub fn new(chain: &str, address: &str, label: &str) -> Self {
        Self {
            chain: chain.trim().to_lowercase(),
            address: address.trim().to_lowercase(),
            label: label.trim().to_string(),
            last_scanned_at: None,
            last_block: None,
        }
    }
}

/// How the transaction list was asked for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TransactionQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub venue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
}

impl TransactionQuery {
    /// Whether a transaction survives this filter.
    ///
    /// Applied in memory by the fallback store and mirrored in SQL by the
    /// Postgres one; kept here so the two cannot drift on what a filter means.
    pub fn keeps(&self, transaction: &Transaction, timezone: &str) -> bool {
        if let Some(year) = self.year {
            let zone: chrono_tz::Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
            if chrono::Datelike::year(&transaction.timestamp.with_timezone(&zone)) != year {
                return false;
            }
        }
        if let Some(asset) = &self.asset {
            let matches = transaction.base_asset.as_str().eq_ignore_ascii_case(asset)
                || transaction
                    .quote_asset
                    .as_ref()
                    .is_some_and(|quote| quote.as_str().eq_ignore_ascii_case(asset));
            if !matches {
                return false;
            }
        }
        if let Some(venue) = &self.venue {
            if !transaction.venue.id.eq_ignore_ascii_case(venue) {
                return false;
            }
        }
        if let Some(kind) = &self.kind {
            if !transaction.kind.as_str().eq_ignore_ascii_case(kind) {
                return false;
            }
        }
        true
    }
}

/// Persistence for an account's crypto history.
#[async_trait]
pub trait TaxStore: Send + Sync {
    /// The whole history, oldest first.
    ///
    /// Unfiltered, because every figure needs it: a year cannot be computed
    /// without the years before it.
    async fn all_transactions(&self, account_id: Uuid) -> Result<Vec<Transaction>>;

    /// A filtered page of the history, newest first, for the list view.
    async fn list_transactions(
        &self,
        account_id: Uuid,
        query: &TransactionQuery,
    ) -> Result<Vec<Transaction>>;

    /// Insert or replace, keyed by the transaction's content-derived id.
    ///
    /// `from_import` distinguishes a bulk upload from a hand edit: an import
    /// must not overwrite a correction the user made by hand.
    async fn upsert(
        &self,
        account_id: Uuid,
        transactions: &[Transaction],
        from_import: bool,
    ) -> Result<usize>;

    async fn delete(&self, account_id: Uuid, id: &str) -> Result<bool>;
    /// Remove every transaction from one venue — undoing an import.
    async fn delete_venue(&self, account_id: Uuid, venue_id: &str) -> Result<usize>;

    async fn settings(&self, account_id: Uuid) -> Result<LedgerSettings>;
    async fn save_settings(&self, account_id: Uuid, settings: &LedgerSettings) -> Result<()>;

    async fn manual_prices(&self, account_id: Uuid) -> Result<Vec<ManualPrice>>;
    async fn set_manual_price(&self, account_id: Uuid, price: &ManualPrice) -> Result<()>;
    async fn delete_manual_price(&self, account_id: Uuid, asset: &str, quote: &str)
        -> Result<bool>;

    async fn wallets(&self, account_id: Uuid) -> Result<Vec<WatchedWallet>>;
    async fn add_wallet(&self, account_id: Uuid, wallet: &WatchedWallet) -> Result<()>;
    async fn remove_wallet(&self, account_id: Uuid, chain: &str, address: &str) -> Result<bool>;
}

/// History held in memory, lost on restart.
#[derive(Default)]
pub struct InMemoryTaxStore {
    transactions: RwLock<HashMap<(Uuid, String), (Transaction, bool)>>,
    settings: RwLock<HashMap<Uuid, LedgerSettings>>,
    prices: RwLock<HashMap<(Uuid, String, String), ManualPrice>>,
    wallets: RwLock<HashMap<(Uuid, String, String), WatchedWallet>>,
}

impl InMemoryTaxStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn poisoned<T>(_: T) -> StoreError {
    StoreError::Backend("in-memory tax store lock was poisoned".to_string())
}

#[async_trait]
impl TaxStore for InMemoryTaxStore {
    async fn all_transactions(&self, account_id: Uuid) -> Result<Vec<Transaction>> {
        let guard = self.transactions.read().map_err(poisoned)?;
        let mut found: Vec<Transaction> = guard
            .iter()
            .filter(|((owner, _), _)| *owner == account_id)
            .map(|(_, (transaction, _))| transaction.clone())
            .collect();
        found.sort_by(|left, right| {
            left.timestamp
                .cmp(&right.timestamp)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(found)
    }

    async fn list_transactions(
        &self,
        account_id: Uuid,
        query: &TransactionQuery,
    ) -> Result<Vec<Transaction>> {
        let timezone = self.settings(account_id).await?.timezone;
        let mut found: Vec<Transaction> = self
            .all_transactions(account_id)
            .await?
            .into_iter()
            .filter(|transaction| query.keeps(transaction, &timezone))
            .collect();

        // Newest first for a list a person reads.
        found.reverse();

        let offset = query.offset.unwrap_or(0);
        let limit = query.limit.unwrap_or(usize::MAX);
        Ok(found.into_iter().skip(offset).take(limit).collect())
    }

    async fn upsert(
        &self,
        account_id: Uuid,
        transactions: &[Transaction],
        from_import: bool,
    ) -> Result<usize> {
        let mut guard = self.transactions.write().map_err(poisoned)?;
        let mut written = 0;

        for transaction in transactions {
            let key = (account_id, transaction.id.clone());
            if from_import {
                // A hand correction outranks a re-import of the same row.
                if let Some((_, edited)) = guard.get(&key) {
                    if *edited {
                        continue;
                    }
                }
            }
            guard.insert(key, (transaction.clone(), !from_import));
            written += 1;
        }
        Ok(written)
    }

    async fn delete(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let mut guard = self.transactions.write().map_err(poisoned)?;
        Ok(guard.remove(&(account_id, id.to_string())).is_some())
    }

    async fn delete_venue(&self, account_id: Uuid, venue_id: &str) -> Result<usize> {
        let mut guard = self.transactions.write().map_err(poisoned)?;
        let before = guard.len();
        guard.retain(|(owner, _), (transaction, _)| {
            *owner != account_id || !transaction.venue.id.eq_ignore_ascii_case(venue_id)
        });
        Ok(before - guard.len())
    }

    async fn settings(&self, account_id: Uuid) -> Result<LedgerSettings> {
        let guard = self.settings.read().map_err(poisoned)?;
        Ok(guard.get(&account_id).cloned().unwrap_or_default())
    }

    async fn save_settings(&self, account_id: Uuid, settings: &LedgerSettings) -> Result<()> {
        let mut guard = self.settings.write().map_err(poisoned)?;
        guard.insert(account_id, settings.clone());
        Ok(())
    }

    async fn manual_prices(&self, account_id: Uuid) -> Result<Vec<ManualPrice>> {
        let guard = self.prices.read().map_err(poisoned)?;
        Ok(guard
            .iter()
            .filter(|((owner, _, _), _)| *owner == account_id)
            .map(|(_, price)| price.clone())
            .collect())
    }

    async fn set_manual_price(&self, account_id: Uuid, price: &ManualPrice) -> Result<()> {
        let mut guard = self.prices.write().map_err(poisoned)?;
        guard.insert(
            (
                account_id,
                price.asset.as_str().to_string(),
                price.quote.as_str().to_string(),
            ),
            price.clone(),
        );
        Ok(())
    }

    async fn delete_manual_price(
        &self,
        account_id: Uuid,
        asset: &str,
        quote: &str,
    ) -> Result<bool> {
        let mut guard = self.prices.write().map_err(poisoned)?;
        Ok(guard
            .remove(&(
                account_id,
                Asset::new(asset).as_str().to_string(),
                Asset::new(quote).as_str().to_string(),
            ))
            .is_some())
    }

    async fn wallets(&self, account_id: Uuid) -> Result<Vec<WatchedWallet>> {
        let guard = self.wallets.read().map_err(poisoned)?;
        Ok(guard
            .iter()
            .filter(|((owner, _, _), _)| *owner == account_id)
            .map(|(_, wallet)| wallet.clone())
            .collect())
    }

    async fn add_wallet(&self, account_id: Uuid, wallet: &WatchedWallet) -> Result<()> {
        let mut guard = self.wallets.write().map_err(poisoned)?;
        guard.insert(
            (account_id, wallet.chain.clone(), wallet.address.clone()),
            wallet.clone(),
        );
        Ok(())
    }

    async fn remove_wallet(&self, account_id: Uuid, chain: &str, address: &str) -> Result<bool> {
        let mut guard = self.wallets.write().map_err(poisoned)?;
        Ok(guard
            .remove(&(
                account_id,
                chain.trim().to_lowercase(),
                address.trim().to_lowercase(),
            ))
            .is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transaction::{TxKind, Venue};
    use rust_decimal_macros::dec;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn buy(when: &str, asset: &str, venue: &str) -> Transaction {
        Transaction::new(
            at(when),
            TxKind::Buy,
            asset,
            dec!(1),
            Venue::exchange(venue),
        )
        .with_quote("JPY", dec!(1000000))
    }

    #[tokio::test]
    async fn history_is_scoped_to_its_account() {
        let store = InMemoryTaxStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();

        store
            .upsert(
                mine,
                &[buy("2026-03-01T00:00:00Z", "BTC", "bitflyer")],
                true,
            )
            .await
            .unwrap();

        assert_eq!(store.all_transactions(mine).await.unwrap().len(), 1);
        assert!(store.all_transactions(theirs).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn re_importing_the_same_row_does_not_duplicate_it() {
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();
        let row = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer");

        store
            .upsert(account, std::slice::from_ref(&row), true)
            .await
            .unwrap();
        store.upsert(account, &[row], true).await.unwrap();

        assert_eq!(store.all_transactions(account).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_import_does_not_overwrite_a_hand_correction() {
        // The one case where content addressing is not enough: a user fixed a
        // row, and re-uploading the export must not undo that.
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        let corrected =
            buy("2026-03-01T00:00:00Z", "BTC", "bitflyer").with_comment("corrected by hand");
        store
            .upsert(account, std::slice::from_ref(&corrected), false)
            .await
            .unwrap();

        let from_file = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer");
        store.upsert(account, &[from_file], true).await.unwrap();

        let stored = store.all_transactions(account).await.unwrap();
        assert_eq!(stored[0].comment, "corrected by hand");
    }

    #[tokio::test]
    async fn a_hand_edit_replaces_what_an_import_left() {
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        store
            .upsert(
                account,
                &[buy("2026-03-01T00:00:00Z", "BTC", "bitflyer")],
                true,
            )
            .await
            .unwrap();

        let edited = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer").with_comment("this is right");
        store.upsert(account, &[edited], false).await.unwrap();

        assert_eq!(
            store.all_transactions(account).await.unwrap()[0].comment,
            "this is right"
        );
    }

    #[tokio::test]
    async fn an_import_can_be_undone_by_venue() {
        // Uploading the wrong file is common; the fix is removing what it
        // brought without touching anything else.
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        store
            .upsert(
                account,
                &[
                    buy("2026-03-01T00:00:00Z", "BTC", "bitflyer"),
                    buy("2026-03-02T00:00:00Z", "ETH", "binance"),
                ],
                true,
            )
            .await
            .unwrap();

        assert_eq!(store.delete_venue(account, "binance").await.unwrap(), 1);
        let left = store.all_transactions(account).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].venue.id, "bitflyer");
    }

    #[tokio::test]
    async fn the_history_comes_back_oldest_first() {
        // Every figure is computed in time order, so the unfiltered read is.
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        store
            .upsert(
                account,
                &[
                    buy("2026-06-01T00:00:00Z", "ETH", "bitflyer"),
                    buy("2026-03-01T00:00:00Z", "BTC", "bitflyer"),
                ],
                true,
            )
            .await
            .unwrap();

        let all = store.all_transactions(account).await.unwrap();
        assert_eq!(all[0].base_asset, Asset::new("BTC"));
    }

    #[tokio::test]
    async fn the_list_view_comes_back_newest_first() {
        // The opposite order, because a person reading a list wants recent
        // activity at the top.
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        store
            .upsert(
                account,
                &[
                    buy("2026-03-01T00:00:00Z", "BTC", "bitflyer"),
                    buy("2026-06-01T00:00:00Z", "ETH", "bitflyer"),
                ],
                true,
            )
            .await
            .unwrap();

        let listed = store
            .list_transactions(account, &TransactionQuery::default())
            .await
            .unwrap();
        assert_eq!(listed[0].base_asset, Asset::new("ETH"));
    }

    #[tokio::test]
    async fn the_list_can_be_filtered_by_year_venue_and_asset() {
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        store
            .upsert(
                account,
                &[
                    buy("2025-03-01T00:00:00Z", "BTC", "bitflyer"),
                    buy("2026-03-01T00:00:00Z", "BTC", "bitflyer"),
                    buy("2026-03-02T00:00:00Z", "ETH", "binance"),
                ],
                true,
            )
            .await
            .unwrap();

        let by_year = store
            .list_transactions(
                account,
                &TransactionQuery {
                    year: Some(2026),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(by_year.len(), 2);

        let by_venue = store
            .list_transactions(
                account,
                &TransactionQuery {
                    venue: Some("binance".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(by_venue.len(), 1);

        let by_asset = store
            .list_transactions(
                account,
                &TransactionQuery {
                    asset: Some("btc".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(by_asset.len(), 2, "asset matching ignores case");
    }

    #[tokio::test]
    async fn a_year_filter_uses_the_accounts_own_calendar() {
        // 16:00 UTC on 31 December is already 1 January in Tokyo.
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        store
            .upsert(
                account,
                &[buy("2026-12-31T16:00:00Z", "BTC", "bitflyer")],
                true,
            )
            .await
            .unwrap();

        let in_2026 = store
            .list_transactions(
                account,
                &TransactionQuery {
                    year: Some(2026),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(in_2026.is_empty());

        let in_2027 = store
            .list_transactions(
                account,
                &TransactionQuery {
                    year: Some(2027),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(in_2027.len(), 1);
    }

    #[tokio::test]
    async fn a_filter_matches_the_asset_on_either_side_of_a_trade() {
        // Asking for BTC should find a trade that gave BTC up for ETH.
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        let swap = Transaction::new(
            at("2026-03-01T00:00:00Z"),
            TxKind::Trade,
            "ETH",
            dec!(20),
            Venue::exchange("binance"),
        )
        .with_quote("BTC", dec!(1));
        store.upsert(account, &[swap], true).await.unwrap();

        let found = store
            .list_transactions(
                account,
                &TransactionQuery {
                    asset: Some("BTC".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
    }

    #[tokio::test]
    async fn settings_default_to_what_the_nta_assumes() {
        let store = InMemoryTaxStore::new();
        let settings = store.settings(Uuid::new_v4()).await.unwrap();
        assert_eq!(settings.method, crate::Method::TotalAverage);
        assert_eq!(settings.base_currency, "JPY");
    }

    #[tokio::test]
    async fn settings_round_trip() {
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();
        let chosen = LedgerSettings {
            method: crate::Method::MovingAverage,
            base_currency: "USD".to_string(),
            timezone: "UTC".to_string(),
        };

        store.save_settings(account, &chosen).await.unwrap();
        assert_eq!(store.settings(account).await.unwrap(), chosen);
    }

    #[tokio::test]
    async fn a_manual_price_can_be_set_and_removed() {
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();
        let price = ManualPrice {
            asset: Asset::new("MYTOKEN"),
            quote: Asset::new("JPY"),
            price: dec!(42),
            note: "last traded".to_string(),
        };

        store.set_manual_price(account, &price).await.unwrap();
        assert_eq!(store.manual_prices(account).await.unwrap().len(), 1);

        assert!(store
            .delete_manual_price(account, "mytoken", "jpy")
            .await
            .unwrap());
        assert!(store.manual_prices(account).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_wallet_address_is_stored_lowercased() {
        // The same address arrives in mixed case from different explorers and
        // would otherwise become two wallets with two scan positions.
        let store = InMemoryTaxStore::new();
        let account = Uuid::new_v4();

        store
            .add_wallet(
                account,
                &WatchedWallet::new("Ethereum", "0xAbCdEf0123456789", "Main"),
            )
            .await
            .unwrap();

        let wallets = store.wallets(account).await.unwrap();
        assert_eq!(wallets[0].chain, "ethereum");
        assert_eq!(wallets[0].address, "0xabcdef0123456789");

        // And removing it works whatever case is typed.
        assert!(store
            .remove_wallet(account, "ETHEREUM", "0xABCDEF0123456789")
            .await
            .unwrap());
    }
}
