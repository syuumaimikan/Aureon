//! Where exchange credentials live.
//!
//! The store never sees a plaintext secret: sealing happens above it, so a
//! backend — or a database dump, or a backup tape — holds ciphertext only.
//! That is why [`StoredCredential`] carries `sealed_*` fields rather than a
//! [`Credentials`](crate::credentials::Credentials).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::credentials::CredentialSummary;

/// One credential as it sits at rest.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredCredential {
    pub exchange: String,
    pub label: String,
    pub sealed_key: String,
    pub sealed_secret: String,
    pub sealed_passphrase: Option<String>,
    /// First characters of the API key, so a user can tell rows apart without
    /// the row holding anything usable.
    pub key_preview: String,
    pub fingerprint: String,
    pub permissions: Option<String>,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl StoredCredential {
    /// What is safe to send to a client.
    pub fn summary(&self) -> CredentialSummary {
        CredentialSummary {
            exchange: self.exchange.clone(),
            label: self.label.clone(),
            key_preview: self.key_preview.clone(),
            fingerprint: self.fingerprint.clone(),
            created_at: self.created_at,
            last_synced_at: self.last_synced_at,
            permissions: self.permissions.clone(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    Backend(String),
    /// The same key, already connected. Adding it twice would sync it twice.
    #[error("that API key is already connected as '{0}'")]
    Duplicate(String),
    #[error("no such connection")]
    NotFound,
}

type Result<T> = std::result::Result<T, StoreError>;

#[async_trait]
pub trait CredentialStore: Send + Sync {
    async fn list(&self, account_id: Uuid) -> Result<Vec<StoredCredential>>;

    async fn get(&self, account_id: Uuid, exchange: &str, label: &str) -> Result<StoredCredential>;

    /// Store a new credential. Fails rather than replaces when the same key is
    /// already connected — a silent replacement would hide that the user has
    /// two of something they believe they have one of.
    async fn insert(&self, account_id: Uuid, credential: StoredCredential) -> Result<()>;

    async fn remove(&self, account_id: Uuid, exchange: &str, label: &str) -> Result<()>;

    /// Record how far a sync reached, so the next resumes.
    async fn mark_synced(
        &self,
        account_id: Uuid,
        exchange: &str,
        label: &str,
        through: DateTime<Utc>,
    ) -> Result<()>;
}

/// An in-memory store, for tests and for running without a database.
#[derive(Debug, Default)]
pub struct InMemoryCredentialStore {
    rows: std::sync::Mutex<Vec<(Uuid, StoredCredential)>>,
}

impl InMemoryCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl CredentialStore for InMemoryCredentialStore {
    async fn list(&self, account_id: Uuid) -> Result<Vec<StoredCredential>> {
        let rows = self.rows.lock().expect("the credential store is poisoned");
        Ok(rows
            .iter()
            .filter(|(owner, _)| *owner == account_id)
            .map(|(_, credential)| credential.clone())
            .collect())
    }

    async fn get(&self, account_id: Uuid, exchange: &str, label: &str) -> Result<StoredCredential> {
        let rows = self.rows.lock().expect("the credential store is poisoned");
        rows.iter()
            .find(|(owner, credential)| {
                *owner == account_id && credential.exchange == exchange && credential.label == label
            })
            .map(|(_, credential)| credential.clone())
            .ok_or(StoreError::NotFound)
    }

    async fn insert(&self, account_id: Uuid, credential: StoredCredential) -> Result<()> {
        let mut rows = self.rows.lock().expect("the credential store is poisoned");
        if let Some((_, existing)) = rows.iter().find(|(owner, existing)| {
            *owner == account_id && existing.fingerprint == credential.fingerprint
        }) {
            return Err(StoreError::Duplicate(existing.label.clone()));
        }
        rows.push((account_id, credential));
        Ok(())
    }

    async fn remove(&self, account_id: Uuid, exchange: &str, label: &str) -> Result<()> {
        let mut rows = self.rows.lock().expect("the credential store is poisoned");
        let before = rows.len();
        rows.retain(|(owner, credential)| {
            !(*owner == account_id && credential.exchange == exchange && credential.label == label)
        });
        if rows.len() == before {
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
        let mut rows = self.rows.lock().expect("the credential store is poisoned");
        let row = rows
            .iter_mut()
            .find(|(owner, credential)| {
                *owner == account_id && credential.exchange == exchange && credential.label == label
            })
            .ok_or(StoreError::NotFound)?;
        row.1.last_synced_at = Some(through);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credential(label: &str, fingerprint: &str) -> StoredCredential {
        StoredCredential {
            exchange: "binance".to_string(),
            label: label.to_string(),
            sealed_key: "sealed".to_string(),
            sealed_secret: "sealed".to_string(),
            sealed_passphrase: None,
            key_preview: "abcd".to_string(),
            fingerprint: fingerprint.to_string(),
            permissions: None,
            last_synced_at: None,
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn the_same_key_cannot_be_connected_twice() {
        // Two copies would sync twice, and nothing on screen would say so.
        let store = InMemoryCredentialStore::new();
        let account = Uuid::new_v4();

        store
            .insert(account, credential("main", "aaaa"))
            .await
            .unwrap();
        let again = store.insert(account, credential("second", "aaaa")).await;

        assert!(matches!(again, Err(StoreError::Duplicate(label)) if label == "main"));
    }

    #[tokio::test]
    async fn two_different_keys_on_one_exchange_are_allowed() {
        // People do hold two accounts at one venue.
        let store = InMemoryCredentialStore::new();
        let account = Uuid::new_v4();

        store
            .insert(account, credential("main", "aaaa"))
            .await
            .unwrap();
        store
            .insert(account, credential("spare", "bbbb"))
            .await
            .unwrap();

        assert_eq!(store.list(account).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn one_account_cannot_see_anothers_credentials() {
        let store = InMemoryCredentialStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();

        store
            .insert(mine, credential("main", "aaaa"))
            .await
            .unwrap();

        assert!(store.list(theirs).await.unwrap().is_empty());
        assert!(matches!(
            store.get(theirs, "binance", "main").await,
            Err(StoreError::NotFound)
        ));
    }

    #[tokio::test]
    async fn the_same_fingerprint_under_two_accounts_is_fine() {
        // A shared machine, or one person with two profiles. The duplicate
        // check is per account, not global.
        let store = InMemoryCredentialStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();

        store
            .insert(mine, credential("main", "aaaa"))
            .await
            .unwrap();
        store
            .insert(theirs, credential("main", "aaaa"))
            .await
            .unwrap();

        assert_eq!(store.list(mine).await.unwrap().len(), 1);
        assert_eq!(store.list(theirs).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_summary_carries_no_secret() {
        // What goes to a client must not contain anything usable, sealed or
        // otherwise — ciphertext is still worth stealing if the key leaks.
        let stored = credential("main", "aaaa");
        let summary = stored.summary();
        let rendered = serde_json::to_string(&summary).unwrap();

        assert!(!rendered.contains("sealed"), "{rendered}");
        assert!(rendered.contains("abcd"));
    }

    #[tokio::test]
    async fn a_sync_records_where_it_reached() {
        let store = InMemoryCredentialStore::new();
        let account = Uuid::new_v4();
        store
            .insert(account, credential("main", "aaaa"))
            .await
            .unwrap();

        let through = Utc::now();
        store
            .mark_synced(account, "binance", "main", through)
            .await
            .unwrap();

        let stored = store.get(account, "binance", "main").await.unwrap();
        assert_eq!(stored.last_synced_at, Some(through));
    }

    #[tokio::test]
    async fn removing_something_that_is_not_there_says_so() {
        let store = InMemoryCredentialStore::new();
        assert!(matches!(
            store.remove(Uuid::new_v4(), "binance", "main").await,
            Err(StoreError::NotFound)
        ));
    }
}
