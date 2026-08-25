//! Where an account's bots and installed plugins live.
//!
//! The trait is here rather than in the storage crate so the strategy engine
//! does not depend on a database, and so a test can exercise install and
//! uninstall without one. `aureon-data` provides the Postgres implementation;
//! [`InMemoryStrategyStore`] is the fallback when persistence is switched off.
//!
//! Every method is scoped to an account. There is no "all strategies" call,
//! because there is no situation in which one user's bots should be readable
//! by another.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use async_trait::async_trait;
use uuid::Uuid;

use crate::plugin::{InstallPlan, InstalledPlugin, PluginManifest};
use crate::rules::Strategy;
use crate::session::DemoSession;

/// Why a strategy or plugin operation failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("no strategy with id {0}")]
    StrategyNotFound(String),
    #[error("no plugin with id {0}")]
    PluginNotFound(String),
    #[error("a plugin with id {0} is already installed")]
    PluginAlreadyInstalled(String),
    #[error("storage failed: {0}")]
    Backend(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Persistence for an account's bots.
#[async_trait]
pub trait StrategyStore: Send + Sync {
    async fn list_strategies(&self, account_id: Uuid) -> Result<Vec<Strategy>>;
    async fn get_strategy(&self, account_id: Uuid, id: &str) -> Result<Option<Strategy>>;
    /// Insert or replace. The caller has already validated the document.
    async fn save_strategy(&self, account_id: Uuid, strategy: &Strategy) -> Result<()>;
    async fn delete_strategy(&self, account_id: Uuid, id: &str) -> Result<bool>;

    async fn list_plugins(&self, account_id: Uuid) -> Result<Vec<InstalledPlugin>>;
    /// Write a plugin's strategies and record the plugin itself.
    ///
    /// Fails with [`StoreError::PluginAlreadyInstalled`] rather than silently
    /// replacing: an upgrade should be a deliberate uninstall and reinstall,
    /// so a user is never surprised by a bot's rules changing underneath them.
    async fn install_plugin(
        &self,
        account_id: Uuid,
        manifest: &PluginManifest,
        plan: &InstallPlan,
    ) -> Result<InstalledPlugin>;
    /// Remove a plugin and every strategy it installed.
    async fn uninstall_plugin(&self, account_id: Uuid, plugin_id: &str) -> Result<usize>;

    /// The account's current demo run, if it has started one.
    async fn demo_session(&self, account_id: Uuid) -> Result<Option<DemoSession>>;

    /// Start or replace the demo run. One per account: "your current target"
    /// has to be a question with one answer.
    async fn save_demo_session(&self, account_id: Uuid, session: &DemoSession) -> Result<()>;

    /// End the run, so the setup screen asks again.
    async fn clear_demo_session(&self, account_id: Uuid) -> Result<bool>;

    /// Every run currently in auto mode, with the account that owns it.
    ///
    /// The background trader's whole input. Scoped to auto sessions in the
    /// query rather than filtered afterwards, so a manual run is never even
    /// loaded into a code path that could place an order.
    async fn auto_demo_sessions(&self) -> Result<Vec<(Uuid, DemoSession)>>;
}

/// Bots held in memory, lost on restart.
///
/// Used when persistence is off. The API warns when this is what is running,
/// because "my bot disappeared" is otherwise a mystery.
#[derive(Default)]
pub struct InMemoryStrategyStore {
    strategies: RwLock<HashMap<(Uuid, String), Strategy>>,
    plugins: Mutex<HashMap<(Uuid, String), InstalledPlugin>>,
    sessions: Mutex<HashMap<Uuid, DemoSession>>,
}

impl InMemoryStrategyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn poisoned<T>(_: T) -> StoreError {
    StoreError::Backend("in-memory store lock was poisoned".to_string())
}

#[async_trait]
impl StrategyStore for InMemoryStrategyStore {
    async fn list_strategies(&self, account_id: Uuid) -> Result<Vec<Strategy>> {
        let guard = self.strategies.read().map_err(poisoned)?;
        let mut found: Vec<Strategy> = guard
            .iter()
            .filter(|((owner, _), _)| *owner == account_id)
            .map(|(_, strategy)| strategy.clone())
            .collect();
        found.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(found)
    }

    async fn get_strategy(&self, account_id: Uuid, id: &str) -> Result<Option<Strategy>> {
        let guard = self.strategies.read().map_err(poisoned)?;
        Ok(guard.get(&(account_id, id.to_string())).cloned())
    }

    async fn save_strategy(&self, account_id: Uuid, strategy: &Strategy) -> Result<()> {
        let mut guard = self.strategies.write().map_err(poisoned)?;
        guard.insert((account_id, strategy.id.clone()), strategy.clone());
        Ok(())
    }

    async fn delete_strategy(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let mut guard = self.strategies.write().map_err(poisoned)?;
        Ok(guard.remove(&(account_id, id.to_string())).is_some())
    }

    async fn list_plugins(&self, account_id: Uuid) -> Result<Vec<InstalledPlugin>> {
        let guard = self.plugins.lock().map_err(poisoned)?;
        let mut found: Vec<InstalledPlugin> = guard
            .iter()
            .filter(|((owner, _), _)| *owner == account_id)
            .map(|(_, plugin)| plugin.clone())
            .collect();
        found.sort_by_key(|plugin| std::cmp::Reverse(plugin.installed_at));
        Ok(found)
    }

    async fn install_plugin(
        &self,
        account_id: Uuid,
        manifest: &PluginManifest,
        plan: &InstallPlan,
    ) -> Result<InstalledPlugin> {
        let key = (account_id, manifest.id.clone());
        let mut plugins = self.plugins.lock().map_err(poisoned)?;
        if plugins.contains_key(&key) {
            return Err(StoreError::PluginAlreadyInstalled(manifest.id.clone()));
        }

        let mut strategies = self.strategies.write().map_err(poisoned)?;
        for strategy in &plan.strategies {
            strategies.insert((account_id, strategy.id.clone()), strategy.clone());
        }

        let record = installed_record(manifest, plan);
        plugins.insert(key, record.clone());
        Ok(record)
    }

    async fn uninstall_plugin(&self, account_id: Uuid, plugin_id: &str) -> Result<usize> {
        let key = (account_id, plugin_id.to_string());
        let mut plugins = self.plugins.lock().map_err(poisoned)?;
        let plugin = plugins
            .remove(&key)
            .ok_or_else(|| StoreError::PluginNotFound(plugin_id.to_string()))?;

        let mut strategies = self.strategies.write().map_err(poisoned)?;
        let mut removed = 0;
        for id in &plugin.strategy_ids {
            if strategies.remove(&(account_id, id.clone())).is_some() {
                removed += 1;
            }
        }
        Ok(removed)
    }

    async fn demo_session(&self, account_id: Uuid) -> Result<Option<DemoSession>> {
        Ok(self
            .sessions
            .lock()
            .map_err(poisoned)?
            .get(&account_id)
            .cloned())
    }

    async fn save_demo_session(&self, account_id: Uuid, session: &DemoSession) -> Result<()> {
        self.sessions
            .lock()
            .map_err(poisoned)?
            .insert(account_id, session.clone());
        Ok(())
    }

    async fn clear_demo_session(&self, account_id: Uuid) -> Result<bool> {
        Ok(self
            .sessions
            .lock()
            .map_err(poisoned)?
            .remove(&account_id)
            .is_some())
    }

    async fn auto_demo_sessions(&self) -> Result<Vec<(Uuid, DemoSession)>> {
        Ok(self
            .sessions
            .lock()
            .map_err(poisoned)?
            .iter()
            .filter(|(_, session)| session.mode.is_auto())
            .map(|(account, session)| (*account, session.clone()))
            .collect())
    }
}

/// The record written when a plugin is installed.
///
/// Shared so the in-memory and Postgres stores cannot disagree about what an
/// installed plugin looks like.
pub fn installed_record(manifest: &PluginManifest, plan: &InstallPlan) -> InstalledPlugin {
    InstalledPlugin {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        description: manifest.description.clone(),
        author: manifest.author.clone(),
        version: manifest.version.clone(),
        tags: manifest.tags.clone(),
        homepage: manifest.homepage.clone(),
        installed_at: chrono::Utc::now(),
        strategy_ids: plan
            .strategies
            .iter()
            .map(|strategy| strategy.id.clone())
            .collect(),
        capabilities: plan.capabilities.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets;

    fn manifest(id: &str) -> PluginManifest {
        let mut strategy = presets::momentum_breakout();
        strategy.id = "momentum".to_string();
        let mut manifest = PluginManifest::from_strategies(id, "Pack", vec![strategy]);
        manifest.author = "Someone".to_string();
        manifest
    }

    #[tokio::test]
    async fn strategies_are_scoped_to_their_account() {
        let store = InMemoryStrategyStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();

        let mut strategy = presets::momentum_breakout();
        strategy.id = "mine".to_string();
        store.save_strategy(mine, &strategy).await.unwrap();

        assert_eq!(store.list_strategies(mine).await.unwrap().len(), 1);
        assert!(store.list_strategies(theirs).await.unwrap().is_empty());
        assert!(store.get_strategy(theirs, "mine").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn installing_writes_the_plugin_and_its_strategies() {
        let store = InMemoryStrategyStore::new();
        let account = Uuid::new_v4();
        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();

        let record = store
            .install_plugin(account, &manifest, &plan)
            .await
            .unwrap();
        assert_eq!(record.strategy_ids, vec!["trend-pack::momentum"]);

        let stored = store
            .get_strategy(account, "trend-pack::momentum")
            .await
            .unwrap()
            .expect("the installed strategy should be readable");
        assert!(!stored.enabled);
    }

    #[tokio::test]
    async fn installing_the_same_plugin_twice_is_refused() {
        let store = InMemoryStrategyStore::new();
        let account = Uuid::new_v4();
        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();

        store
            .install_plugin(account, &manifest, &plan)
            .await
            .unwrap();
        let error = store
            .install_plugin(account, &manifest, &plan)
            .await
            .expect_err("a second install should be refused");
        assert!(matches!(error, StoreError::PluginAlreadyInstalled(_)));
    }

    #[tokio::test]
    async fn uninstalling_removes_only_that_plugins_strategies() {
        let store = InMemoryStrategyStore::new();
        let account = Uuid::new_v4();

        let mut own = presets::dip_buyer();
        own.id = "my-own-bot".to_string();
        store.save_strategy(account, &own).await.unwrap();

        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();
        store
            .install_plugin(account, &manifest, &plan)
            .await
            .unwrap();

        let removed = store.uninstall_plugin(account, "trend-pack").await.unwrap();
        assert_eq!(removed, 1);
        assert!(store
            .get_strategy(account, "my-own-bot")
            .await
            .unwrap()
            .is_some());
        assert!(store.list_plugins(account).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn uninstalling_something_that_is_not_installed_says_so() {
        let store = InMemoryStrategyStore::new();
        let error = store
            .uninstall_plugin(Uuid::new_v4(), "absent")
            .await
            .expect_err("this should not succeed");
        assert!(matches!(error, StoreError::PluginNotFound(_)));
    }

    #[tokio::test]
    async fn one_accounts_install_does_not_appear_in_anothers_list() {
        let store = InMemoryStrategyStore::new();
        let mine = Uuid::new_v4();
        let theirs = Uuid::new_v4();
        let manifest = manifest("trend-pack");
        let plan = manifest.install_plan().unwrap();

        store.install_plugin(mine, &manifest, &plan).await.unwrap();

        assert_eq!(store.list_plugins(mine).await.unwrap().len(), 1);
        assert!(store.list_plugins(theirs).await.unwrap().is_empty());
        // And the same plugin can be installed by someone else.
        assert!(store.install_plugin(theirs, &manifest, &plan).await.is_ok());
    }
}
