//! Integration tests for the crypto history store.
//!
//! Same reasoning as the other `postgres_*` suites: this SQL is built as
//! strings. A JSONB round trip that loses a fee, or an upsert that overwrites
//! a hand correction, type-checks perfectly and shows up as a wrong number on
//! someone's tax return.

mod support;

use aureon_data::PostgresTaxStore;
use aureon_tax::{
    store::{ManualPrice, TaxStore, TransactionQuery, WatchedWallet},
    Asset, LedgerSettings, Method, Transaction, TxKind, Venue,
};
use chrono::{DateTime, Utc};
use rust_decimal_macros::dec;
use support::with_database;
use uuid::Uuid;

fn at(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .unwrap()
        .with_timezone(&Utc)
}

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

fn buy(when: &str, asset: &str, venue: &str) -> Transaction {
    Transaction::new(
        at(when),
        TxKind::Buy,
        asset,
        dec!(0.5),
        Venue::exchange(venue),
    )
    .with_quote("JPY", dec!(4500000))
    .with_fee("JPY", dec!(675))
}

#[tokio::test]
async fn the_migration_creates_the_crypto_tables() {
    with_database(|db| async move {
        for table in [
            "account_crypto_transactions",
            "account_tax_settings",
            "account_manual_prices",
            "account_wallets",
        ] {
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

#[tokio::test]
async fn a_transaction_round_trips_with_its_fee_and_both_sides() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let original = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer");

        store
            .upsert(owner, std::slice::from_ref(&original), true)
            .await
            .unwrap();
        let stored = store.all_transactions(owner).await.unwrap();

        // Compared whole: a fee lost in the JSONB round trip changes the gain
        // without changing anything a user would notice.
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0], original);
    })
    .await;
}

#[tokio::test]
async fn a_satoshi_level_amount_keeps_its_precision() {
    with_database(|db| async move {
        // Rounding one here changes a cost basis, and the error compounds
        // across every later disposal of that asset.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let tiny = Transaction::new(
            at("2026-03-01T00:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.00000001),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(0.09));

        store
            .upsert(owner, std::slice::from_ref(&tiny), true)
            .await
            .unwrap();
        assert_eq!(
            store.all_transactions(owner).await.unwrap()[0].base_amount,
            dec!(0.00000001)
        );
    })
    .await;
}

#[tokio::test]
async fn re_importing_the_same_file_does_not_double_the_history() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let row = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer");

        store
            .upsert(owner, std::slice::from_ref(&row), true)
            .await
            .unwrap();
        store
            .upsert(owner, std::slice::from_ref(&row), true)
            .await
            .unwrap();

        assert_eq!(store.all_transactions(owner).await.unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn an_import_does_not_overwrite_a_hand_correction() {
    with_database(|db| async move {
        // The one case content addressing does not cover: a user fixed a row,
        // and re-uploading the export must not silently undo it.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let corrected =
            buy("2026-03-01T00:00:00Z", "BTC", "bitflyer").with_comment("corrected by hand");
        store
            .upsert(owner, std::slice::from_ref(&corrected), false)
            .await
            .unwrap();

        let from_file = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer");
        store
            .upsert(owner, std::slice::from_ref(&from_file), true)
            .await
            .unwrap();

        assert_eq!(
            store.all_transactions(owner).await.unwrap()[0].comment,
            "corrected by hand"
        );
    })
    .await;
}

#[tokio::test]
async fn a_hand_edit_replaces_what_an_import_left() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let imported = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer");
        store
            .upsert(owner, std::slice::from_ref(&imported), true)
            .await
            .unwrap();

        let edited = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer").with_comment("this is right");
        store
            .upsert(owner, std::slice::from_ref(&edited), false)
            .await
            .unwrap();

        assert_eq!(
            store.all_transactions(owner).await.unwrap()[0].comment,
            "this is right"
        );
    })
    .await;
}

#[tokio::test]
async fn one_accounts_history_is_invisible_to_another() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let mine = account(&db.pool).await;
        let theirs = account(&db.pool).await;

        let row = buy("2026-03-01T00:00:00Z", "BTC", "bitflyer");
        store
            .upsert(mine, std::slice::from_ref(&row), true)
            .await
            .unwrap();

        assert_eq!(store.all_transactions(mine).await.unwrap().len(), 1);
        assert!(store.all_transactions(theirs).await.unwrap().is_empty());
        // And deleting it as someone else must do nothing.
        assert!(!store.delete(theirs, &row.id).await.unwrap());
        assert_eq!(store.all_transactions(mine).await.unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn an_import_can_be_undone_by_venue() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .upsert(
                owner,
                &[
                    buy("2026-03-01T00:00:00Z", "BTC", "bitflyer"),
                    buy("2026-03-02T00:00:00Z", "ETH", "binance"),
                ],
                true,
            )
            .await
            .unwrap();

        assert_eq!(store.delete_venue(owner, "BINANCE").await.unwrap(), 1);
        let left = store.all_transactions(owner).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].venue.id, "bitflyer");
    })
    .await;
}

#[tokio::test]
async fn the_history_comes_back_oldest_first() {
    with_database(|db| async move {
        // Every figure is computed in time order.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .upsert(
                owner,
                &[
                    buy("2026-06-01T00:00:00Z", "ETH", "bitflyer"),
                    buy("2026-03-01T00:00:00Z", "BTC", "bitflyer"),
                ],
                true,
            )
            .await
            .unwrap();

        let all = store.all_transactions(owner).await.unwrap();
        assert_eq!(all[0].base_asset, Asset::new("BTC"));
    })
    .await;
}

#[tokio::test]
async fn the_list_view_comes_back_newest_first_and_filters() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .upsert(
                owner,
                &[
                    buy("2025-03-01T00:00:00Z", "BTC", "bitflyer"),
                    buy("2026-03-01T00:00:00Z", "BTC", "bitflyer"),
                    buy("2026-03-02T00:00:00Z", "ETH", "binance"),
                ],
                true,
            )
            .await
            .unwrap();

        let all = store
            .list_transactions(owner, &TransactionQuery::default())
            .await
            .unwrap();
        assert_eq!(all[0].base_asset, Asset::new("ETH"), "newest first");

        let by_venue = store
            .list_transactions(
                owner,
                &TransactionQuery {
                    venue: Some("binance".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(by_venue.len(), 1);

        let by_year = store
            .list_transactions(
                owner,
                &TransactionQuery {
                    year: Some(2026),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(by_year.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn a_year_filter_uses_the_accounts_own_calendar() {
    with_database(|db| async move {
        // 16:00 UTC on 31 December is already 1 January in Tokyo. Filtering in
        // SQL on the raw timestamp would put this in the wrong year.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .upsert(
                owner,
                &[buy("2026-12-31T16:00:00Z", "BTC", "bitflyer")],
                true,
            )
            .await
            .unwrap();

        assert!(store
            .list_transactions(
                owner,
                &TransactionQuery {
                    year: Some(2026),
                    ..Default::default()
                }
            )
            .await
            .unwrap()
            .is_empty());

        assert_eq!(
            store
                .list_transactions(
                    owner,
                    &TransactionQuery {
                        year: Some(2027),
                        ..Default::default()
                    }
                )
                .await
                .unwrap()
                .len(),
            1
        );
    })
    .await;
}

#[tokio::test]
async fn settings_default_to_what_the_nta_assumes() {
    with_database(|db| async move {
        // No row means the account has not chosen, and 総平均法 applies —
        // not an error, and not some other method.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let settings = store.settings(owner).await.unwrap();
        assert_eq!(settings.method, Method::TotalAverage);
        assert_eq!(settings.base_currency, "JPY");
        assert_eq!(settings.timezone, "Asia/Tokyo");
    })
    .await;
}

#[tokio::test]
async fn settings_round_trip_and_replace() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let chosen = LedgerSettings {
            method: Method::MovingAverage,
            base_currency: "USD".to_string(),
            timezone: "UTC".to_string(),
        };
        store.save_settings(owner, &chosen).await.unwrap();
        assert_eq!(store.settings(owner).await.unwrap(), chosen);

        // Saving again must update rather than fail on the primary key.
        let changed = LedgerSettings {
            method: Method::TotalAverage,
            ..chosen
        };
        store.save_settings(owner, &changed).await.unwrap();
        assert_eq!(
            store.settings(owner).await.unwrap().method,
            Method::TotalAverage
        );
    })
    .await;
}

#[tokio::test]
async fn a_manual_price_keeps_the_exact_decimal_it_was_given() {
    with_database(|db| async move {
        // Stored as text rather than NUMERIC so a user's figure survives
        // exactly; a silently rounded price changes every figure it touches.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let price = ManualPrice {
            asset: Asset::new("MYTOKEN"),
            quote: Asset::new("JPY"),
            price: dec!(0.000123456789),
            note: "last traded".to_string(),
        };
        store.set_manual_price(owner, &price).await.unwrap();

        let stored = store.manual_prices(owner).await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].price, dec!(0.000123456789));
        assert_eq!(stored[0].note, "last traded");
    })
    .await;
}

#[tokio::test]
async fn a_manual_price_is_found_whatever_case_is_typed() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .set_manual_price(
                owner,
                &ManualPrice {
                    asset: Asset::new("mytoken"),
                    quote: Asset::new("jpy"),
                    price: dec!(42),
                    note: String::new(),
                },
            )
            .await
            .unwrap();

        assert!(store
            .delete_manual_price(owner, "MYTOKEN", "JPY")
            .await
            .unwrap());
        assert!(store.manual_prices(owner).await.unwrap().is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_wallet_is_stored_lowercased_and_keeps_its_scan_position() {
    with_database(|db| async move {
        // The same address arrives in mixed case from different explorers and
        // would otherwise become two wallets with two scan positions.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .add_wallet(
                owner,
                &WatchedWallet::new("Ethereum", "0xAbCdEf0123456789", "Main"),
            )
            .await
            .unwrap();

        let mut scanned = WatchedWallet::new("ethereum", "0xabcdef0123456789", "Main");
        scanned.last_block = Some(21_000_000);
        scanned.last_scanned_at = Some(at("2026-03-01T00:00:00Z"));
        store.add_wallet(owner, &scanned).await.unwrap();

        let wallets = store.wallets(owner).await.unwrap();
        assert_eq!(wallets.len(), 1, "one address, one wallet");
        assert_eq!(wallets[0].chain, "ethereum");
        assert_eq!(wallets[0].last_block, Some(21_000_000));
    })
    .await;
}

#[tokio::test]
async fn a_relabelled_wallet_does_not_lose_where_the_last_scan_reached() {
    with_database(|db| async move {
        // Otherwise renaming a wallet would rescan it from genesis.
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let mut scanned = WatchedWallet::new("ethereum", "0xabc0000000000000", "Main");
        scanned.last_block = Some(21_000_000);
        store.add_wallet(owner, &scanned).await.unwrap();

        store
            .add_wallet(
                owner,
                &WatchedWallet::new("ethereum", "0xabc0000000000000", "Renamed"),
            )
            .await
            .unwrap();

        let wallets = store.wallets(owner).await.unwrap();
        assert_eq!(wallets[0].label, "Renamed");
        assert_eq!(wallets[0].last_block, Some(21_000_000));
    })
    .await;
}

#[tokio::test]
async fn deleting_an_account_takes_its_whole_crypto_history_with_it() {
    with_database(|db| async move {
        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .upsert(
                owner,
                &[buy("2026-03-01T00:00:00Z", "BTC", "bitflyer")],
                true,
            )
            .await
            .unwrap();
        store
            .save_settings(owner, &LedgerSettings::default())
            .await
            .unwrap();
        store
            .add_wallet(
                owner,
                &WatchedWallet::new("ethereum", "0xabc0000000000000", ""),
            )
            .await
            .unwrap();
        store
            .set_manual_price(
                owner,
                &ManualPrice {
                    asset: Asset::new("MYTOKEN"),
                    quote: Asset::new("JPY"),
                    price: dec!(1),
                    note: String::new(),
                },
            )
            .await
            .unwrap();

        sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(owner)
            .execute(&db.pool)
            .await
            .unwrap();

        for table in [
            "account_crypto_transactions",
            "account_tax_settings",
            "account_manual_prices",
            "account_wallets",
        ] {
            let left: i64 = sqlx::query_scalar(&format!(
                "SELECT COUNT(*) FROM {table} WHERE account_id = $1"
            ))
            .bind(owner)
            .fetch_one(&db.pool)
            .await
            .unwrap();
            assert_eq!(left, 0, "{table} kept rows for a deleted account");
        }
    })
    .await;
}

#[tokio::test]
async fn an_imported_history_computes_to_a_gain() {
    with_database(|db| async move {
        // The end-to-end point: rows in, a realised gain out, through the
        // same store the API uses.
        use aureon_tax::{Engine, PriceTable};
        use std::collections::BTreeMap;

        let store = PostgresTaxStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        store
            .upsert(
                owner,
                &[
                    Transaction::new(
                        at("2026-03-01T00:00:00Z"),
                        TxKind::Buy,
                        "BTC",
                        dec!(1),
                        Venue::exchange("bitflyer"),
                    )
                    .with_quote("JPY", dec!(9000000)),
                    Transaction::new(
                        at("2026-06-01T00:00:00Z"),
                        TxKind::Sell,
                        "BTC",
                        dec!(1),
                        Venue::exchange("bitflyer"),
                    )
                    .with_quote("JPY", dec!(11000000)),
                ],
                true,
            )
            .await
            .unwrap();

        let history = store.all_transactions(owner).await.unwrap();
        let settings = store.settings(owner).await.unwrap();
        let prices = PriceTable::new("test");
        let engine = Engine::new(settings.method, settings.base(), &prices);
        let result = engine.run(&history, &BTreeMap::new()).unwrap();

        assert_eq!(result.total_gain(), dec!(2000000));
    })
    .await;
}
