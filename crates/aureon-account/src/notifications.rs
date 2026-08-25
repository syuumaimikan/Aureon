//! Where an account's alerts and push subscriptions live.
//!
//! The trait is here rather than in the storage crate so the alert engine does
//! not depend on a database, and so the notification flow can be tested end to
//! end without one.
//!
//! Alerts and push subscriptions are one store because they are one decision:
//! raising an alert and delivering it are the same operation from the caller's
//! point of view, and splitting them would let one succeed while the other
//! silently did not.

use std::collections::HashMap;
use std::sync::RwLock;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::alerts::Alert;
use crate::error::{AccountError, Result};

/// One device that has agreed to receive notifications.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushSubscription {
    pub id: Uuid,
    pub account_id: Uuid,
    /// Where the push service expects the message. Also the identity: a
    /// browser issues a new endpoint rather than reusing one.
    pub endpoint: String,
    /// The device's public key, base64url.
    pub p256dh: String,
    /// The device's 16-byte auth secret, base64url.
    pub auth: String,
    /// Which device this is, for a "signed-in devices" list.
    pub device_label: String,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sent_at: Option<DateTime<Utc>>,
}

/// Persistence for alerts and the devices they are pushed to.
#[async_trait]
pub trait NotificationStore: Send + Sync {
    /// The inbox, newest first.
    async fn list_alerts(&self, account_id: Uuid, unread_only: bool) -> Result<Vec<Alert>>;
    /// Record newly raised alerts.
    async fn insert_alerts(&self, alerts: &[Alert]) -> Result<()>;
    async fn mark_read(&self, account_id: Uuid, alert_id: Uuid) -> Result<bool>;
    async fn mark_all_read(&self, account_id: Uuid) -> Result<usize>;
    /// Alerts raised for one instrument since a cutoff, for the cooldown check.
    async fn recent_for(
        &self,
        account_id: Uuid,
        symbol: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<Alert>>;

    async fn list_subscriptions(&self, account_id: Uuid) -> Result<Vec<PushSubscription>>;
    /// Insert, or replace one with the same endpoint.
    ///
    /// A browser hands back the same endpoint on every page load, so this must
    /// be an upsert: otherwise one device collects a row per visit and gets a
    /// notification per row.
    async fn upsert_subscription(&self, subscription: &PushSubscription) -> Result<()>;
    /// Remove a subscription by endpoint. Returns whether one was there.
    async fn delete_subscription(&self, endpoint: &str) -> Result<bool>;
    /// Note that a push service accepted a message for this endpoint.
    async fn touch_subscription(&self, endpoint: &str, at: DateTime<Utc>) -> Result<()>;
}

/// Alerts and subscriptions held in memory, lost on restart.
#[derive(Default)]
pub struct InMemoryNotificationStore {
    alerts: RwLock<HashMap<Uuid, Vec<Alert>>>,
    subscriptions: RwLock<HashMap<String, PushSubscription>>,
}

impl InMemoryNotificationStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn poisoned<T>(_: T) -> AccountError {
    AccountError::Storage("in-memory notification store lock was poisoned".to_string())
}

#[async_trait]
impl NotificationStore for InMemoryNotificationStore {
    async fn list_alerts(&self, account_id: Uuid, unread_only: bool) -> Result<Vec<Alert>> {
        let guard = self.alerts.read().map_err(poisoned)?;
        let mut found: Vec<Alert> = guard
            .get(&account_id)
            .map(|list| {
                list.iter()
                    .filter(|alert| !unread_only || !alert.read)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        found.sort_by_key(|alert| std::cmp::Reverse(alert.triggered_at));
        Ok(found)
    }

    async fn insert_alerts(&self, alerts: &[Alert]) -> Result<()> {
        let mut guard = self.alerts.write().map_err(poisoned)?;
        for alert in alerts {
            guard
                .entry(alert.account_id)
                .or_default()
                .push(alert.clone());
        }
        Ok(())
    }

    async fn mark_read(&self, account_id: Uuid, alert_id: Uuid) -> Result<bool> {
        let mut guard = self.alerts.write().map_err(poisoned)?;
        let Some(list) = guard.get_mut(&account_id) else {
            return Ok(false);
        };
        for alert in list.iter_mut() {
            if alert.id == alert_id {
                alert.read = true;
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn mark_all_read(&self, account_id: Uuid) -> Result<usize> {
        let mut guard = self.alerts.write().map_err(poisoned)?;
        let Some(list) = guard.get_mut(&account_id) else {
            return Ok(0);
        };
        let mut changed = 0;
        for alert in list.iter_mut() {
            if !alert.read {
                alert.read = true;
                changed += 1;
            }
        }
        Ok(changed)
    }

    async fn recent_for(
        &self,
        account_id: Uuid,
        symbol: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<Alert>> {
        let guard = self.alerts.read().map_err(poisoned)?;
        Ok(guard
            .get(&account_id)
            .map(|list| {
                list.iter()
                    .filter(|alert| {
                        alert.triggered_at >= since
                            && alert.instrument.symbol.eq_ignore_ascii_case(symbol)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn list_subscriptions(&self, account_id: Uuid) -> Result<Vec<PushSubscription>> {
        let guard = self.subscriptions.read().map_err(poisoned)?;
        Ok(guard
            .values()
            .filter(|subscription| subscription.account_id == account_id)
            .cloned()
            .collect())
    }

    async fn upsert_subscription(&self, subscription: &PushSubscription) -> Result<()> {
        let mut guard = self.subscriptions.write().map_err(poisoned)?;
        guard.insert(subscription.endpoint.clone(), subscription.clone());
        Ok(())
    }

    async fn delete_subscription(&self, endpoint: &str) -> Result<bool> {
        let mut guard = self.subscriptions.write().map_err(poisoned)?;
        Ok(guard.remove(endpoint).is_some())
    }

    async fn touch_subscription(&self, endpoint: &str, at: DateTime<Utc>) -> Result<()> {
        let mut guard = self.subscriptions.write().map_err(poisoned)?;
        if let Some(subscription) = guard.get_mut(endpoint) {
            subscription.last_sent_at = Some(at);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{AlertKind, Severity};
    use crate::model::InstrumentRef;

    fn alert(account: Uuid, symbol: &str) -> Alert {
        Alert {
            id: Uuid::new_v4(),
            account_id: account,
            instrument: InstrumentRef::new(symbol, "stock", Some("NASDAQ")),
            kind: AlertKind::PriceSurge,
            severity: Severity::Notable,
            triggered_at: Utc::now(),
            change: 0.07,
            price: 100.0,
            confidence: None,
            title_en: "up".to_string(),
            title_ja: "上昇".to_string(),
            body_en: "up 7%".to_string(),
            body_ja: "7%上昇".to_string(),
            read: false,
        }
    }

    fn subscription(account: Uuid, endpoint: &str) -> PushSubscription {
        PushSubscription {
            id: Uuid::new_v4(),
            account_id: account,
            endpoint: endpoint.to_string(),
            p256dh: "key".to_string(),
            auth: "secret".to_string(),
            device_label: "Test device".to_string(),
            created_at: Utc::now(),
            last_sent_at: None,
        }
    }

    #[tokio::test]
    async fn alerts_are_scoped_to_their_account() {
        let store = InMemoryNotificationStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();

        store.insert_alerts(&[alert(mine, "AAPL")]).await.unwrap();

        assert_eq!(store.list_alerts(mine, false).await.unwrap().len(), 1);
        assert!(store.list_alerts(theirs, false).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_inbox_is_newest_first() {
        let store = InMemoryNotificationStore::new();
        let account = Uuid::new_v4();

        let mut older = alert(account, "AAPL");
        older.triggered_at = Utc::now() - chrono::Duration::hours(2);
        older.title_en = "older".to_string();
        let newer = alert(account, "AAPL");

        // Inserted oldest-last, to prove the ordering is not insertion order.
        store.insert_alerts(&[newer.clone(), older]).await.unwrap();

        let inbox = store.list_alerts(account, false).await.unwrap();
        assert_eq!(inbox[0].id, newer.id);
    }

    #[tokio::test]
    async fn unread_only_filters_the_inbox() {
        let store = InMemoryNotificationStore::new();
        let account = Uuid::new_v4();
        let first = alert(account, "AAPL");
        store
            .insert_alerts(&[first.clone(), alert(account, "NVDA")])
            .await
            .unwrap();

        assert!(store.mark_read(account, first.id).await.unwrap());
        assert_eq!(store.list_alerts(account, true).await.unwrap().len(), 1);
        assert_eq!(store.list_alerts(account, false).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn one_account_cannot_mark_anothers_alert_read() {
        let store = InMemoryNotificationStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();
        let ours = alert(mine, "AAPL");
        store
            .insert_alerts(std::slice::from_ref(&ours))
            .await
            .unwrap();

        assert!(!store.mark_read(theirs, ours.id).await.unwrap());
        assert!(!store.list_alerts(mine, false).await.unwrap()[0].read);
    }

    #[tokio::test]
    async fn marking_all_read_reports_how_many_changed() {
        let store = InMemoryNotificationStore::new();
        let account = Uuid::new_v4();
        store
            .insert_alerts(&[alert(account, "AAPL"), alert(account, "NVDA")])
            .await
            .unwrap();

        assert_eq!(store.mark_all_read(account).await.unwrap(), 2);
        // Already-read alerts are not counted again.
        assert_eq!(store.mark_all_read(account).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn the_cooldown_lookup_finds_only_the_right_symbol_and_window() {
        let store = InMemoryNotificationStore::new();
        let account = Uuid::new_v4();

        let mut old = alert(account, "AAPL");
        old.triggered_at = Utc::now() - chrono::Duration::hours(5);
        store
            .insert_alerts(&[alert(account, "AAPL"), alert(account, "NVDA"), old])
            .await
            .unwrap();

        let since = Utc::now() - chrono::Duration::hours(1);
        let recent = store.recent_for(account, "AAPL", since).await.unwrap();
        assert_eq!(
            recent.len(),
            1,
            "the 5-hour-old alert is outside the window"
        );
        assert_eq!(recent[0].instrument.symbol, "AAPL");
    }

    #[tokio::test]
    async fn resubscribing_with_the_same_endpoint_replaces_rather_than_duplicates() {
        // A browser hands back the same endpoint on every page load. Without
        // the upsert, one device would get a notification per visit ever made.
        let store = InMemoryNotificationStore::new();
        let account = Uuid::new_v4();

        store
            .upsert_subscription(&subscription(account, "https://push/abc"))
            .await
            .unwrap();
        let mut again = subscription(account, "https://push/abc");
        again.device_label = "Renamed".to_string();
        store.upsert_subscription(&again).await.unwrap();

        let all = store.list_subscriptions(account).await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].device_label, "Renamed");
    }

    #[tokio::test]
    async fn subscriptions_are_scoped_to_their_account() {
        let store = InMemoryNotificationStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();

        store
            .upsert_subscription(&subscription(mine, "https://push/mine"))
            .await
            .unwrap();
        store
            .upsert_subscription(&subscription(theirs, "https://push/theirs"))
            .await
            .unwrap();

        assert_eq!(store.list_subscriptions(mine).await.unwrap().len(), 1);
        assert_eq!(
            store.list_subscriptions(mine).await.unwrap()[0].endpoint,
            "https://push/mine"
        );
    }

    #[tokio::test]
    async fn deleting_a_subscription_reports_whether_one_was_there() {
        let store = InMemoryNotificationStore::new();
        let account = Uuid::new_v4();
        store
            .upsert_subscription(&subscription(account, "https://push/abc"))
            .await
            .unwrap();

        assert!(store.delete_subscription("https://push/abc").await.unwrap());
        assert!(!store.delete_subscription("https://push/abc").await.unwrap());
    }

    #[tokio::test]
    async fn touching_an_absent_endpoint_is_not_an_error() {
        // A subscription can be deleted between a send starting and finishing;
        // failing the whole send loop over it would be worse than doing nothing.
        let store = InMemoryNotificationStore::new();
        assert!(store
            .touch_subscription("https://push/gone", Utc::now())
            .await
            .is_ok());
    }
}
