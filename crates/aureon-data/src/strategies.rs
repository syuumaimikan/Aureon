//! Postgres-backed trading bots and installed plugins.
//!
//! This is what lets a bot written on a desktop show up on a phone, and what
//! stops one disappearing when the server restarts.
//!
//! The strategy document is stored as JSONB rather than shredded into rule
//! tables. It is the same structure the API returns, the builder edits, and a
//! plugin file carries — a second representation could disagree with the one
//! the user was shown, and for something that places orders that is not a
//! trade worth making. `name`, `enabled` and `plugin_id` are lifted out as
//! columns because the list view sorts and filters on them.

use async_trait::async_trait;
use aureon_strategy::{
    plugin::{InstallPlan, InstalledPlugin, PluginManifest},
    session::{AiSymbol, DemoMode, DemoSession},
    store::{installed_record, Result, StoreError, StrategyStore},
    Strategy,
};
use sqlx::{types::Json, PgPool, Row};
use uuid::Uuid;

/// Bots stored in Postgres.
#[derive(Clone)]
pub struct PostgresStrategyStore {
    pool: PgPool,
}

impl PostgresStrategyStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn backend(error: sqlx::Error) -> StoreError {
    StoreError::Backend(error.to_string())
}

#[async_trait]
impl StrategyStore for PostgresStrategyStore {
    async fn list_strategies(&self, account_id: Uuid) -> Result<Vec<Strategy>> {
        let rows = sqlx::query(
            "SELECT document FROM account_strategies WHERE account_id = $1 ORDER BY name",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .map(|row| row.get::<Json<Strategy>, _>("document").0)
            .collect())
    }

    async fn get_strategy(&self, account_id: Uuid, id: &str) -> Result<Option<Strategy>> {
        let row = sqlx::query(
            "SELECT document FROM account_strategies WHERE account_id = $1 AND id = $2",
        )
        .bind(account_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?;

        Ok(row.map(|row| row.get::<Json<Strategy>, _>("document").0))
    }

    async fn save_strategy(&self, account_id: Uuid, strategy: &Strategy) -> Result<()> {
        // The plugin an id belongs to is derived from the id, not taken from
        // the caller: a request must not be able to claim a strategy came from
        // a plugin it did not, which would make uninstall delete the wrong rows.
        let plugin_id = aureon_strategy::plugin_of(&strategy.id);

        sqlx::query(
            "INSERT INTO account_strategies \
                 (account_id, id, name, enabled, plugin_id, document, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW()) \
             ON CONFLICT (account_id, id) DO UPDATE SET \
                 name = EXCLUDED.name, \
                 enabled = EXCLUDED.enabled, \
                 plugin_id = EXCLUDED.plugin_id, \
                 document = EXCLUDED.document, \
                 updated_at = NOW()",
        )
        .bind(account_id)
        .bind(&strategy.id)
        .bind(&strategy.name)
        .bind(strategy.enabled)
        .bind(plugin_id)
        .bind(Json(strategy))
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(())
    }

    async fn delete_strategy(&self, account_id: Uuid, id: &str) -> Result<bool> {
        let result =
            sqlx::query("DELETE FROM account_strategies WHERE account_id = $1 AND id = $2")
                .bind(account_id)
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(backend)?;

        Ok(result.rows_affected() > 0)
    }

    async fn list_plugins(&self, account_id: Uuid) -> Result<Vec<InstalledPlugin>> {
        let rows = sqlx::query(
            "SELECT manifest FROM account_plugins WHERE account_id = $1 \
             ORDER BY installed_at DESC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .map(|row| row.get::<Json<InstalledPlugin>, _>("manifest").0)
            .collect())
    }

    async fn install_plugin(
        &self,
        account_id: Uuid,
        manifest: &PluginManifest,
        plan: &InstallPlan,
    ) -> Result<InstalledPlugin> {
        // One transaction, so a failure partway through cannot leave strategies
        // installed with no plugin row to uninstall them by.
        let mut tx = self.pool.begin().await.map_err(backend)?;

        let already: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM account_plugins WHERE account_id = $1 AND id = $2)",
        )
        .bind(account_id)
        .bind(&manifest.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(backend)?;

        if already {
            return Err(StoreError::PluginAlreadyInstalled(manifest.id.clone()));
        }

        let record = installed_record(manifest, plan);

        for strategy in &plan.strategies {
            sqlx::query(
                "INSERT INTO account_strategies \
                     (account_id, id, name, enabled, plugin_id, document, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW()) \
                 ON CONFLICT (account_id, id) DO UPDATE SET \
                     name = EXCLUDED.name, \
                     enabled = EXCLUDED.enabled, \
                     plugin_id = EXCLUDED.plugin_id, \
                     document = EXCLUDED.document, \
                     updated_at = NOW()",
            )
            .bind(account_id)
            .bind(&strategy.id)
            .bind(&strategy.name)
            .bind(strategy.enabled)
            .bind(&manifest.id)
            .bind(Json(strategy))
            .execute(&mut *tx)
            .await
            .map_err(backend)?;
        }

        sqlx::query(
            "INSERT INTO account_plugins \
                 (account_id, id, name, version, manifest, installed_at) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(account_id)
        .bind(&record.id)
        .bind(&record.name)
        .bind(&record.version)
        .bind(Json(&record))
        .bind(record.installed_at)
        .execute(&mut *tx)
        .await
        .map_err(backend)?;

        tx.commit().await.map_err(backend)?;
        Ok(record)
    }

    async fn uninstall_plugin(&self, account_id: Uuid, plugin_id: &str) -> Result<usize> {
        let mut tx = self.pool.begin().await.map_err(backend)?;

        let removed = sqlx::query("DELETE FROM account_plugins WHERE account_id = $1 AND id = $2")
            .bind(account_id)
            .bind(plugin_id)
            .execute(&mut *tx)
            .await
            .map_err(backend)?;

        if removed.rows_affected() == 0 {
            return Err(StoreError::PluginNotFound(plugin_id.to_string()));
        }

        // Deleted by `plugin_id` rather than by the recorded id list, so a
        // strategy added by a later version of the plugin cannot be orphaned.
        let strategies =
            sqlx::query("DELETE FROM account_strategies WHERE account_id = $1 AND plugin_id = $2")
                .bind(account_id)
                .bind(plugin_id)
                .execute(&mut *tx)
                .await
                .map_err(backend)?;

        tx.commit().await.map_err(backend)?;
        Ok(strategies.rows_affected() as usize)
    }

    async fn demo_session(&self, account_id: Uuid) -> Result<Option<DemoSession>> {
        let Some(row) = sqlx::query(
            "SELECT target_amount, target_date, mode, starting_equity, bot_ids, ai_symbols, execution_mode, execution_latency_seconds, started_at              FROM account_demo_sessions WHERE account_id = $1",
        )
        .bind(account_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(backend)?
        else {
            return Ok(None);
        };

        // An unreadable mode falls back to manual rather than failing the
        // read. The safe reading of a value this build does not understand is
        // "do not trade by yourself" -- refusing to load the session at all
        // would instead hide the user's target from them.
        let mode = row
            .get::<String, _>("mode")
            .parse()
            .unwrap_or(DemoMode::Manual);

        Ok(Some(DemoSession {
            target_amount: row.get("target_amount"),
            target_date: row.get("target_date"),
            mode,
            starting_equity: row.get("starting_equity"),
            started_at: row.get("started_at"),
            bot_ids: row.get::<Json<Vec<String>>, _>("bot_ids").0,
            ai_symbols: row.get::<Json<Vec<AiSymbol>>, _>("ai_symbols").0,
            // An unreadable mode falls back to instant, the mode that cannot
            // surprise anyone with a pending order.
            execution: row
                .get::<String, _>("execution_mode")
                .parse()
                .unwrap_or_default(),
            execution_latency_seconds: row.get::<i32, _>("execution_latency_seconds") as i64,
        }))
    }

    async fn save_demo_session(&self, account_id: Uuid, session: &DemoSession) -> Result<()> {
        sqlx::query(
            "INSERT INTO account_demo_sessions              (account_id, target_amount, target_date, mode, starting_equity, bot_ids,               ai_symbols, execution_mode, execution_latency_seconds, started_at, updated_at)              VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NOW())              ON CONFLICT (account_id) DO UPDATE SET                target_amount = EXCLUDED.target_amount,                target_date = EXCLUDED.target_date,                mode = EXCLUDED.mode,                starting_equity = EXCLUDED.starting_equity,                bot_ids = EXCLUDED.bot_ids,                ai_symbols = EXCLUDED.ai_symbols,                execution_mode = EXCLUDED.execution_mode,                execution_latency_seconds = EXCLUDED.execution_latency_seconds,                started_at = EXCLUDED.started_at,                updated_at = NOW()",
        )
        .bind(account_id)
        .bind(session.target_amount)
        .bind(session.target_date)
        .bind(session.mode.as_str())
        .bind(session.starting_equity)
        .bind(Json(&session.bot_ids))
        .bind(Json(&session.ai_symbols))
        .bind(session.execution.as_str())
        .bind(session.execution_latency_seconds as i32)
        .bind(session.started_at)
        .execute(&self.pool)
        .await
        .map_err(backend)?;
        Ok(())
    }

    async fn clear_demo_session(&self, account_id: Uuid) -> Result<bool> {
        let done = sqlx::query("DELETE FROM account_demo_sessions WHERE account_id = $1")
            .bind(account_id)
            .execute(&self.pool)
            .await
            .map_err(backend)?;
        Ok(done.rows_affected() > 0)
    }

    async fn auto_demo_sessions(&self) -> Result<Vec<(Uuid, DemoSession)>> {
        // Filtered in the query, not afterwards: a manual run must never
        // reach a code path that could place an order.
        let rows = sqlx::query(
            "SELECT account_id, target_amount, target_date, starting_equity, bot_ids,                     ai_symbols, execution_mode, execution_latency_seconds, started_at              FROM account_demo_sessions WHERE mode = 'auto'",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows
            .into_iter()
            .map(|row| {
                (
                    row.get::<Uuid, _>("account_id"),
                    DemoSession {
                        target_amount: row.get("target_amount"),
                        target_date: row.get("target_date"),
                        mode: DemoMode::Auto,
                        starting_equity: row.get("starting_equity"),
                        started_at: row.get("started_at"),
                        bot_ids: row.get::<Json<Vec<String>>, _>("bot_ids").0,
                        ai_symbols: row.get::<Json<Vec<AiSymbol>>, _>("ai_symbols").0,
                        execution: row
                            .get::<String, _>("execution_mode")
                            .parse()
                            .unwrap_or_default(),
                        execution_latency_seconds: row.get::<i32, _>("execution_latency_seconds")
                            as i64,
                    },
                )
            })
            .collect())
    }
}
