//! Where real holdings live.

use async_trait::async_trait;
use uuid::Uuid;

use crate::holdings::{Dividend, Holding};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    Backend(String),
    #[error("no such holding")]
    NotFound,
}

type Result<T> = std::result::Result<T, StoreError>;

#[async_trait]
pub trait HoldingStore: Send + Sync {
    async fn holdings(&self, account_id: Uuid) -> Result<Vec<Holding>>;
    /// Insert or replace by id.
    async fn save_holding(&self, account_id: Uuid, holding: &Holding) -> Result<()>;
    async fn delete_holding(&self, account_id: Uuid, id: &str) -> Result<bool>;

    async fn dividends(&self, account_id: Uuid) -> Result<Vec<Dividend>>;
    async fn save_dividend(&self, account_id: Uuid, dividend: &Dividend) -> Result<()>;
    async fn delete_dividend(&self, account_id: Uuid, id: &str) -> Result<bool>;
}

/// Holdings held in memory, lost on restart.
#[derive(Debug, Default)]
pub struct InMemoryHoldingStore {
    holdings: std::sync::Mutex<Vec<(Uuid, Holding)>>,
    dividends: std::sync::Mutex<Vec<(Uuid, Dividend)>>,
}

impl InMemoryHoldingStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl HoldingStore for InMemoryHoldingStore {
    async fn holdings(&self, account_id: Uuid) -> Result<Vec<Holding>> {
        let rows = self.holdings.lock().expect("the holding store is poisoned");
        Ok(rows
            .iter()
            .filter(|(owner, _)| *owner == account_id)
            .map(|(_, holding)| holding.clone())
            .collect())
    }

    async fn save_holding(&self, account_id: Uuid, holding: &Holding) -> Result<()> {
        let mut rows = self.holdings.lock().expect("the holding store is poisoned");
        if let Some(existing) = rows
            .iter_mut()
            .find(|(owner, entry)| *owner == account_id && entry.id == holding.id)
        {
            existing.1 = holding.clone();
        } else {
            rows.push((account_id, holding.clone()));
        }
        Ok(())
    }

    async fn delete_holding(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let mut rows = self.holdings.lock().expect("the holding store is poisoned");
        let before = rows.len();
        rows.retain(|(owner, entry)| !(*owner == account_id && entry.id == id));
        Ok(rows.len() != before)
    }

    async fn dividends(&self, account_id: Uuid) -> Result<Vec<Dividend>> {
        let rows = self
            .dividends
            .lock()
            .expect("the holding store is poisoned");
        Ok(rows
            .iter()
            .filter(|(owner, _)| *owner == account_id)
            .map(|(_, dividend)| dividend.clone())
            .collect())
    }

    async fn save_dividend(&self, account_id: Uuid, dividend: &Dividend) -> Result<()> {
        let mut rows = self
            .dividends
            .lock()
            .expect("the holding store is poisoned");
        if let Some(existing) = rows
            .iter_mut()
            .find(|(owner, entry)| *owner == account_id && entry.id == dividend.id)
        {
            existing.1 = dividend.clone();
        } else {
            rows.push((account_id, dividend.clone()));
        }
        Ok(())
    }

    async fn delete_dividend(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let mut rows = self
            .dividends
            .lock()
            .expect("the holding store is poisoned");
        let before = rows.len();
        rows.retain(|(owner, entry)| !(*owner == account_id && entry.id == id));
        Ok(rows.len() != before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::holdings::HoldingSource;
    use chrono::Utc;

    fn holding(id: &str, symbol: &str) -> Holding {
        Holding {
            id: id.to_string(),
            symbol: symbol.to_string(),
            asset_class: "stock".to_string(),
            exchange: Some("TSE".to_string()),
            quantity: 100.0,
            average_price: 3000.0,
            currency: "JPY".to_string(),
            acquired_at: Utc::now(),
            source: HoldingSource::Manual,
            note: String::new(),
            updated_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn saving_the_same_id_replaces_rather_than_duplicates() {
        // Editing a holding must not leave two rows claiming different sizes
        // of the same position.
        let store = InMemoryHoldingStore::new();
        let account = Uuid::new_v4();

        store
            .save_holding(account, &holding("a", "7203"))
            .await
            .unwrap();
        let mut edited = holding("a", "7203");
        edited.quantity = 250.0;
        store.save_holding(account, &edited).await.unwrap();

        let rows = store.holdings(account).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].quantity, 250.0);
    }

    #[tokio::test]
    async fn one_account_cannot_see_anothers_holdings() {
        let store = InMemoryHoldingStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();

        store
            .save_holding(mine, &holding("a", "7203"))
            .await
            .unwrap();
        assert!(store.holdings(theirs).await.unwrap().is_empty());
        assert!(!store.delete_holding(theirs, "a").await.unwrap());
        assert_eq!(store.holdings(mine).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn deleting_something_that_is_not_there_reports_false() {
        let store = InMemoryHoldingStore::new();
        assert!(!store.delete_holding(Uuid::new_v4(), "nope").await.unwrap());
    }
}
