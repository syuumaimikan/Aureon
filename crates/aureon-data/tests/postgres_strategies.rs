//! Integration tests for the strategy and plugin store.
//!
//! Same reasoning as `postgres_accounts`: this SQL is built as strings, so a
//! wrong column name or a JSONB round trip that loses a rule type-checks
//! perfectly and fails only when a user opens their bot list.
//!
//! Set `AUREON_TEST_DATABASE_URL` to use an existing server, and
//! `AUREON_REQUIRE_DATABASE=1` to make a missing one fail rather than skip.

mod support;

use aureon_data::PostgresStrategyStore;
use aureon_strategy::{
    plugin::PluginManifest, presets, store::StoreError, Sizing, Strategy, StrategyStore,
};
use support::with_database;
use uuid::Uuid;

/// An account row to hang strategies off, since they are foreign-keyed to one.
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

fn strategy(id: &str) -> Strategy {
    let mut strategy = presets::momentum_breakout();
    strategy.id = id.to_string();
    strategy
}

fn manifest(id: &str) -> PluginManifest {
    let mut inner = presets::momentum_breakout();
    inner.id = "momentum".to_string();
    let mut manifest = PluginManifest::from_strategies(id, "Trend Pack", vec![inner]);
    manifest.author = "Someone".to_string();
    manifest
}

// ------------------------------------------------------------------ schema

#[tokio::test]
async fn the_migration_creates_the_strategy_tables() {
    with_database(|db| async move {
        for table in ["account_strategies", "account_plugins"] {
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

// -------------------------------------------------------------- strategies

#[tokio::test]
async fn a_strategy_round_trips_with_every_rule_intact() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let original = strategy("momentum");

        store.save_strategy(owner, &original).await.unwrap();
        let loaded = store
            .get_strategy(owner, "momentum")
            .await
            .unwrap()
            .expect("the strategy should be readable");

        // Compared whole: a rule or guard silently lost in the JSONB round
        // trip would change what the bot does without changing its name.
        assert_eq!(loaded, original);
    })
    .await;
}

#[tokio::test]
async fn saving_the_same_id_twice_replaces_rather_than_duplicates() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let mut first = strategy("momentum");
        store.save_strategy(owner, &first).await.unwrap();

        first.name = "Renamed".to_string();
        first.enabled = true;
        store.save_strategy(owner, &first).await.unwrap();

        let all = store.list_strategies(owner).await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "Renamed");
        assert!(all[0].enabled);
    })
    .await;
}

#[tokio::test]
async fn one_accounts_bots_are_invisible_to_another() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let mine = account(&db.pool).await;
        let theirs = account(&db.pool).await;

        store.save_strategy(mine, &strategy("mine")).await.unwrap();

        assert_eq!(store.list_strategies(mine).await.unwrap().len(), 1);
        assert!(store.list_strategies(theirs).await.unwrap().is_empty());
        assert!(store.get_strategy(theirs, "mine").await.unwrap().is_none());
        // And deleting it as someone else must not work.
        assert!(!store.delete_strategy(theirs, "mine").await.unwrap());
        assert!(store.get_strategy(mine, "mine").await.unwrap().is_some());
    })
    .await;
}

#[tokio::test]
async fn deleting_a_strategy_that_is_not_there_reports_false() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        assert!(!store.delete_strategy(owner, "absent").await.unwrap());
    })
    .await;
}

#[tokio::test]
async fn deleting_an_account_takes_its_bots_with_it() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        store
            .save_strategy(owner, &strategy("momentum"))
            .await
            .unwrap();

        sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(owner)
            .execute(&db.pool)
            .await
            .unwrap();

        let orphans: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM account_strategies WHERE account_id = $1")
                .bind(owner)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(orphans, 0, "the cascade should have removed them");
    })
    .await;
}

#[tokio::test]
async fn a_risk_sized_rule_survives_the_round_trip_with_its_numbers() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        // The sizing that bounds the loss per trade. If its fields were lost
        // in serialization the bot would still run, and size differently.
        let mut original = strategy("risk-sized");
        for rule in &mut original.rules {
            if let aureon_strategy::Action::Buy { sizing } = &mut rule.action {
                *sizing = Sizing::RiskFraction {
                    risk_fraction: 0.0125,
                    stop_loss_pct: 0.037,
                };
            }
        }

        store.save_strategy(owner, &original).await.unwrap();
        let loaded = store
            .get_strategy(owner, "risk-sized")
            .await
            .unwrap()
            .unwrap();

        let sizing = loaded
            .rules
            .iter()
            .find_map(|rule| match rule.action {
                aureon_strategy::Action::Buy { sizing } => Some(sizing),
                _ => None,
            })
            .expect("the buy rule should still be there");
        assert_eq!(
            sizing,
            Sizing::RiskFraction {
                risk_fraction: 0.0125,
                stop_loss_pct: 0.037
            }
        );
    })
    .await;
}

// ----------------------------------------------------------------- plugins

#[tokio::test]
async fn installing_writes_the_plugin_and_its_strategies() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();

        let record = store.install_plugin(owner, &manifest, &plan).await.unwrap();
        assert_eq!(record.strategy_ids, vec!["trend-pack::momentum"]);

        let installed = store
            .get_strategy(owner, "trend-pack::momentum")
            .await
            .unwrap()
            .expect("the plugin's strategy should be stored");
        assert!(
            !installed.enabled,
            "an installed bot must not arrive already running"
        );

        let plugins = store.list_plugins(owner).await.unwrap();
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].capabilities, plan.capabilities);
    })
    .await;
}

#[tokio::test]
async fn installing_the_same_plugin_twice_is_refused() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();

        store.install_plugin(owner, &manifest, &plan).await.unwrap();
        let error = store
            .install_plugin(owner, &manifest, &plan)
            .await
            .expect_err("a second install should be refused");
        assert!(matches!(error, StoreError::PluginAlreadyInstalled(_)));
    })
    .await;
}

#[tokio::test]
async fn a_failed_install_leaves_nothing_behind() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();

        store.install_plugin(owner, &manifest, &plan).await.unwrap();
        let before = store.list_strategies(owner).await.unwrap().len();

        // A second install fails after the strategy upserts have run inside
        // the transaction. Nothing may be left half-written.
        let mut second = manifest.clone();
        second.strategies[0].name = "Changed By A Failed Install".to_string();
        let second_plan = second.install_plan().unwrap();
        let _ = store.install_plugin(owner, &second, &second_plan).await;

        let after = store.list_strategies(owner).await.unwrap();
        assert_eq!(after.len(), before);
        assert_ne!(
            after[0].name, "Changed By A Failed Install",
            "the rolled-back transaction must not have rewritten the strategy"
        );
    })
    .await;
}

#[tokio::test]
async fn uninstalling_removes_the_plugins_bots_and_leaves_your_own() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        let mut own = presets::dip_buyer();
        own.id = "my-own-bot".to_string();
        store.save_strategy(owner, &own).await.unwrap();

        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();
        store.install_plugin(owner, &manifest, &plan).await.unwrap();

        let removed = store.uninstall_plugin(owner, "trend-pack").await.unwrap();
        assert_eq!(removed, 1);

        let left = store.list_strategies(owner).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "my-own-bot");
        assert!(store.list_plugins(owner).await.unwrap().is_empty());
    })
    .await;
}

#[tokio::test]
async fn uninstalling_something_that_is_not_installed_says_so() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;
        let error = store
            .uninstall_plugin(owner, "absent")
            .await
            .expect_err("this should not succeed");
        assert!(matches!(error, StoreError::PluginNotFound(_)));
    })
    .await;
}

#[tokio::test]
async fn uninstalling_does_not_reach_into_another_account() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let mine = account(&db.pool).await;
        let theirs = account(&db.pool).await;
        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();

        store.install_plugin(mine, &manifest, &plan).await.unwrap();
        store
            .install_plugin(theirs, &manifest, &plan)
            .await
            .unwrap();

        store.uninstall_plugin(mine, "trend-pack").await.unwrap();

        assert_eq!(store.list_plugins(theirs).await.unwrap().len(), 1);
        assert!(store
            .get_strategy(theirs, "trend-pack::momentum")
            .await
            .unwrap()
            .is_some());
    })
    .await;
}

#[tokio::test]
async fn the_plugin_a_strategy_belongs_to_is_derived_from_its_id() {
    with_database(|db| async move {
        let store = PostgresStrategyStore::new(db.pool.clone());
        let owner = account(&db.pool).await;

        // Saved through the ordinary path, but named as though it came from a
        // plugin. Uninstalling that plugin should still find it, because the
        // column is derived from the id rather than taken from the request.
        let mut smuggled = presets::dip_buyer();
        smuggled.id = "trend-pack::extra".to_string();
        store.save_strategy(owner, &smuggled).await.unwrap();

        let plugin_id: Option<String> = sqlx::query_scalar(
            "SELECT plugin_id FROM account_strategies WHERE account_id = $1 AND id = $2",
        )
        .bind(owner)
        .bind("trend-pack::extra")
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(plugin_id.as_deref(), Some("trend-pack"));

        // And a hand-written id belongs to no plugin.
        store
            .save_strategy(owner, &strategy("plain"))
            .await
            .unwrap();
        let none: Option<String> = sqlx::query_scalar(
            "SELECT plugin_id FROM account_strategies WHERE account_id = $1 AND id = $2",
        )
        .bind(owner)
        .bind("plain")
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(none, None);
    })
    .await;
}
