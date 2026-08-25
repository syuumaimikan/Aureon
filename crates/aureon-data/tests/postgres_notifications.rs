//! Integration tests for the alert inbox and push subscriptions.
//!
//! The inbox is what a notification refers to. If a push arrived and the alert
//! behind it was not there, the user would be woken for nothing they can act
//! on — so these check the SQL that keeps it, which the compiler cannot.

mod support;

use aureon_account::{
    alerts::{Alert, AlertKind, Severity},
    notifications::NotificationStore,
    InstrumentRef, PushSubscription,
};
use aureon_data::PostgresNotificationStore;
use chrono::{Duration, Utc};
use support::with_database;
use uuid::Uuid;

async fn account(pool: &sqlx::PgPool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO accounts (id, email, display_name, password_hash) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(format!("{id}@example.com"))
    .bind("Test Person")
    .bind("not-a-real-hash")
    .execute(pool)
    .await
    .expect("an account should be insertable");
    id
}

fn alert(account: Uuid, symbol: &str) -> Alert {
    Alert {
        id: Uuid::new_v4(),
        account_id: account,
        instrument: InstrumentRef::new(symbol, "stock", Some("NASDAQ")),
        kind: AlertKind::PriceSurge,
        severity: Severity::Notable,
        triggered_at: Utc::now(),
        change: 0.072,
        price: 187.25,
        confidence: Some(0.81),
        title_en: "AAPL up 7.2%".to_string(),
        title_ja: "AAPL が7.2%上昇".to_string(),
        body_en: "in the last 12 bars".to_string(),
        body_ja: "直近12本で".to_string(),
        read: false,
    }
}

fn subscription(account: Uuid, endpoint: &str) -> PushSubscription {
    PushSubscription {
        id: Uuid::new_v4(),
        account_id: account,
        endpoint: endpoint.to_string(),
        p256dh: "BPublicKeyBytes".to_string(),
        auth: "AuthSecret".to_string(),
        device_label: "Windows PC".to_string(),
        created_at: Utc::now(),
        last_sent_at: None,
    }
}

#[tokio::test]
async fn the_migration_creates_the_notification_tables() {
    with_database(|db| async move {
        for table in ["account_alerts", "account_push_subscriptions"] {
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
    })
    .await;
}

// ------------------------------------------------------------------ alerts

#[tokio::test]
async fn an_alert_round_trips_with_both_languages_intact() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let original = alert(owner, "AAPL");

        store
            .insert_alerts(std::slice::from_ref(&original))
            .await
            .unwrap();
        let inbox = store.list_alerts(owner, false).await.unwrap();

        // Compared whole: the Japanese text is what a Japanese user is pushed,
        // and losing it in the round trip would show them English silently.
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0], original);
    })
    .await;
}

#[tokio::test]
async fn the_inbox_comes_back_newest_first() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let mut older = alert(owner, "AAPL");
        older.triggered_at = Utc::now() - Duration::hours(3);
        let newer = alert(owner, "NVDA");

        // Inserted oldest-last, so insertion order cannot be what is checked.
        store.insert_alerts(&[newer.clone(), older]).await.unwrap();

        let inbox = store.list_alerts(owner, false).await.unwrap();
        assert_eq!(inbox[0].id, newer.id);
    })
    .await;
}

#[tokio::test]
async fn marking_read_updates_the_column_and_the_document_together() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let raised = alert(owner, "AAPL");
        store
            .insert_alerts(std::slice::from_ref(&raised))
            .await
            .unwrap();

        assert!(store.mark_read(owner, raised.id).await.unwrap());

        // The column drives `unread_only`; the document is what the client
        // reads. If they disagreed, an alert would look unread in the list and
        // be filtered out of the unread view — or the reverse.
        let column: bool = sqlx::query_scalar("SELECT read FROM account_alerts WHERE id = $1")
            .bind(raised.id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert!(column);

        let inbox = store.list_alerts(owner, false).await.unwrap();
        assert!(inbox[0].read, "the stored document still says unread");
        assert!(store.list_alerts(owner, true).await.unwrap().is_empty());
    })
    .await;
}

#[tokio::test]
async fn one_account_cannot_mark_anothers_alert_read() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let mine = account(&db.pool).await;
        let theirs = account(&db.pool).await;
        let ours = alert(mine, "AAPL");
        store
            .insert_alerts(std::slice::from_ref(&ours))
            .await
            .unwrap();

        // The id is a UUID, but guessing one must not be enough.
        assert!(!store.mark_read(theirs, ours.id).await.unwrap());
        assert!(!store.list_alerts(mine, false).await.unwrap()[0].read);
    })
    .await;
}

#[tokio::test]
async fn marking_all_read_touches_only_the_callers_unread_alerts() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let mine = account(&db.pool).await;
        let theirs = account(&db.pool).await;

        store
            .insert_alerts(&[
                alert(mine, "AAPL"),
                alert(mine, "NVDA"),
                alert(theirs, "TSLA"),
            ])
            .await
            .unwrap();

        assert_eq!(store.mark_all_read(mine).await.unwrap(), 2);
        // Already read, so not counted a second time.
        assert_eq!(store.mark_all_read(mine).await.unwrap(), 0);
        assert_eq!(store.list_alerts(theirs, true).await.unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn the_cooldown_lookup_is_scoped_to_the_symbol_and_the_window() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let mut stale = alert(owner, "AAPL");
        stale.triggered_at = Utc::now() - Duration::hours(6);

        store
            .insert_alerts(&[alert(owner, "AAPL"), alert(owner, "NVDA"), stale])
            .await
            .unwrap();

        let recent = store
            .recent_for(owner, "AAPL", Utc::now() - Duration::hours(1))
            .await
            .unwrap();

        assert_eq!(
            recent.len(),
            1,
            "the six-hour-old alert is outside the window"
        );
        assert_eq!(recent[0].instrument.symbol, "AAPL");
    })
    .await;
}

#[tokio::test]
async fn the_cooldown_lookup_matches_a_symbol_regardless_of_case() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        store.insert_alerts(&[alert(owner, "AAPL")]).await.unwrap();

        // A missed match here means the cooldown does not apply and the user
        // is notified repeatedly about the same move.
        let found = store
            .recent_for(owner, "aapl", Utc::now() - Duration::hours(1))
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn inserting_the_same_alert_twice_does_not_duplicate_it() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let raised = alert(owner, "AAPL");

        store
            .insert_alerts(std::slice::from_ref(&raised))
            .await
            .unwrap();
        store.insert_alerts(&[raised]).await.unwrap();

        assert_eq!(store.list_alerts(owner, false).await.unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn deleting_an_account_takes_its_inbox_with_it() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        store.insert_alerts(&[alert(owner, "AAPL")]).await.unwrap();

        sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(owner)
            .execute(&db.pool)
            .await
            .unwrap();

        let orphans: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM account_alerts WHERE account_id = $1")
                .bind(owner)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(orphans, 0);
    })
    .await;
}

// ----------------------------------------------------------- subscriptions

#[tokio::test]
async fn a_subscription_round_trips() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let original = subscription(owner, "https://push.example.com/abc");

        store.upsert_subscription(&original).await.unwrap();
        let all = store.list_subscriptions(owner).await.unwrap();

        assert_eq!(all.len(), 1);
        assert_eq!(all[0].endpoint, original.endpoint);
        assert_eq!(all[0].p256dh, original.p256dh);
        assert_eq!(all[0].auth, original.auth);
        assert_eq!(all[0].device_label, "Windows PC");
        assert_eq!(all[0].last_sent_at, None);
    })
    .await;
}

#[tokio::test]
async fn resubscribing_with_the_same_endpoint_replaces_rather_than_duplicates() {
    with_database(|db| async move {
        // A browser hands back the same endpoint on every page load. Without
        // the upsert, one device would collect a row per visit and receive a
        // notification per row.
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .upsert_subscription(&subscription(owner, "https://push.example.com/abc"))
            .await
            .unwrap();

        let mut again = subscription(owner, "https://push.example.com/abc");
        again.device_label = "Renamed".to_string();
        again.p256dh = "BRotatedKey".to_string();
        store.upsert_subscription(&again).await.unwrap();

        let all = store.list_subscriptions(owner).await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].device_label, "Renamed");
        assert_eq!(all[0].p256dh, "BRotatedKey");
    })
    .await;
}

#[tokio::test]
async fn a_shared_device_stops_notifying_the_previous_user() {
    with_database(|db| async move {
        // The endpoint belongs to the browser, not the account. If a second
        // person signs in on the same machine, the first must stop receiving
        // notifications there.
        let store = PostgresNotificationStore::new(db.pool.clone());
        let first = account(&db.pool).await;
        let second = account(&db.pool).await;
        let endpoint = "https://push.example.com/shared";

        store
            .upsert_subscription(&subscription(first, endpoint))
            .await
            .unwrap();
        store
            .upsert_subscription(&subscription(second, endpoint))
            .await
            .unwrap();

        assert!(store.list_subscriptions(first).await.unwrap().is_empty());
        assert_eq!(store.list_subscriptions(second).await.unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn subscriptions_are_scoped_to_their_account() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let mine = account(&db.pool).await;
        let theirs = account(&db.pool).await;

        store
            .upsert_subscription(&subscription(mine, "https://push.example.com/mine"))
            .await
            .unwrap();
        store
            .upsert_subscription(&subscription(theirs, "https://push.example.com/theirs"))
            .await
            .unwrap();

        let mine_only = store.list_subscriptions(mine).await.unwrap();
        assert_eq!(mine_only.len(), 1);
        assert_eq!(mine_only[0].endpoint, "https://push.example.com/mine");
    })
    .await;
}

#[tokio::test]
async fn deleting_a_subscription_reports_whether_one_was_there() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let endpoint = "https://push.example.com/abc";
        store
            .upsert_subscription(&subscription(owner, endpoint))
            .await
            .unwrap();

        assert!(store.delete_subscription(endpoint).await.unwrap());
        assert!(!store.delete_subscription(endpoint).await.unwrap());
    })
    .await;
}

#[tokio::test]
async fn touching_records_when_a_push_was_last_accepted() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let endpoint = "https://push.example.com/abc";
        store
            .upsert_subscription(&subscription(owner, endpoint))
            .await
            .unwrap();

        let at = Utc::now();
        store.touch_subscription(endpoint, at).await.unwrap();

        let stored = store.list_subscriptions(owner).await.unwrap();
        let recorded = stored[0].last_sent_at.expect("last_sent_at should be set");
        assert!((recorded - at).num_seconds().abs() < 2);
    })
    .await;
}

#[tokio::test]
async fn touching_an_endpoint_that_is_gone_is_not_an_error() {
    with_database(|db| async move {
        // A subscription can be deleted between a send starting and finishing.
        // Failing there would abort the loop for every other device.
        let store = PostgresNotificationStore::new(db.pool.clone());
        assert!(store
            .touch_subscription("https://push.example.com/gone", Utc::now())
            .await
            .is_ok());
    })
    .await;
}

#[tokio::test]
async fn deleting_an_account_takes_its_devices_with_it() {
    with_database(|db| async move {
        let store = PostgresNotificationStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        store
            .upsert_subscription(&subscription(owner, "https://push.example.com/abc"))
            .await
            .unwrap();

        sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(owner)
            .execute(&db.pool)
            .await
            .unwrap();

        let orphans: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM account_push_subscriptions WHERE account_id = $1",
        )
        .bind(owner)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            orphans, 0,
            "a deleted account must not keep being pushed to"
        );
    })
    .await;
}
