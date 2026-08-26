//! Aureon's HTTP and WebSocket surface, as a library.
//!
//! The server is a library rather than only a binary so it can be started
//! **in-process** by something that is not a terminal — specifically the
//! desktop and mobile apps, which embed the whole backend instead of asking
//! the user to run a second process.
//!
//! ```no_run
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! use aureon_api::{ServerConfig, ServerHandle};
//!
//! // Bind an ephemeral port and serve until the handle is dropped.
//! let handle = ServerHandle::spawn(ServerConfig::from_env().with_port(0)).await?;
//! println!("listening on {}", handle.base_url());
//! # Ok(())
//! # }
//! ```

pub mod auth;
pub mod autotrader;
pub mod config;
pub mod error;
pub mod resolver;
pub mod routes;
pub mod security;
pub mod services;
pub mod state;
pub mod ui;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use aureon_account::{
    AccountStore, InMemoryAccountStore, InMemoryNotificationStore, NotificationStore,
};
use aureon_core::Timeframe;
use aureon_data::{
    connect, run_migrations, seed_default_market_universe, DatabaseConfig, NoopPredictionLedger,
    PostgresAccountStore, PostgresCredentialStore, PostgresHoldingStore, PostgresNotificationStore,
    PostgresPredictionLedger, PostgresStrategyStore, PostgresTaxStore, PredictionLedger,
};
use aureon_exchange::{
    credentials::Vault,
    store::{CredentialStore, InMemoryCredentialStore},
};
use aureon_market::EtherscanScanner;
use aureon_market::{
    MarketDataService, MockMarketDataProvider, SymbolSearchProvider,
    YahooFinanceMarketDataProvider, YahooSymbolSearchProvider,
};
use aureon_notify::{PushSender, VapidKey};
use aureon_paper_trading::DEFAULT_INITIAL_CASH;
use aureon_portfolio::store::{HoldingStore, InMemoryHoldingStore};
use aureon_strategy::{InMemoryStrategyStore, StrategyStore};
use aureon_tax::{ChainScanner, InMemoryTaxStore, TaxStore};
use axum::Router;
use tokio::net::TcpListener;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;

pub use config::ServerConfig;
pub use state::{AppState, AppStateConfig};

use crate::services::sync_market_universe;

/// Build the application state from a configuration.
///
/// Separate from [`router`] so an embedder can inspect or reuse the state —
/// the desktop app reads the resolved trading mode from it to decide what to
/// show before the first request is served.
pub async fn build_state(
    config: &ServerConfig,
) -> Result<Arc<AppState>, Box<dyn std::error::Error>> {
    // The mock provider is for offline development only; it has no symbol
    // search because there is nothing real to search.
    let (market_data, symbol_search): (MarketDataService, Option<Arc<dyn SymbolSearchProvider>>) =
        match config.market_data_provider.as_str() {
            "mock" => (
                MarketDataService::new(Arc::new(MockMarketDataProvider)),
                None,
            ),
            other => {
                if other != "yahoo" {
                    tracing::warn!(
                        provider = other,
                        "unknown market data provider, falling back to yahoo"
                    );
                }
                (
                    MarketDataService::new(Arc::new(YahooFinanceMarketDataProvider::new(
                        config.market_data_base_url.clone(),
                    ))),
                    Some(Arc::new(YahooSymbolSearchProvider::default())),
                )
            }
        };

    let database_pool = if config.enable_db_persistence {
        let database_config = DatabaseConfig::from_env();
        match connect(&database_config).await {
            Ok(pool) => {
                // A failed migration used to be a warning. That is the worst
                // possible outcome: the server starts, reports itself
                // healthy, and then fails on the first query against a table
                // that was never created. Persistence was explicitly asked
                // for, so a half-migrated database is a startup failure.
                if let Err(error) = run_migrations(&pool).await {
                    tracing::error!(
                        error = %error,
                        "database migrations failed; refusing to start against a \
                         half-migrated database"
                    );
                    return Err(format!("database migrations failed: {error}").into());
                }
                if let Err(error) = seed_default_market_universe(&pool).await {
                    // Seeding is not load-bearing: the catalog has a built-in
                    // fallback, so this one stays a warning.
                    tracing::warn!(error = %error, "failed to seed default market universe");
                }
                Some(pool)
            }
            Err(error) => {
                tracing::error!(
                    error = %error,
                    "could not reach PostgreSQL. Set ENABLE_DB_PERSISTENCE=false to run \
                     without it, but accounts will not survive a restart."
                );
                return Err(format!("could not connect to PostgreSQL: {error}").into());
            }
        }
    } else {
        None
    };

    // Accounts, bots, alerts and crypto history persist only when there is a
    // database. Without one they live in memory, which means a restart signs
    // everyone out and takes the rest with it -- worth saying out loud rather
    // than leaving to be discovered.
    #[allow(clippy::type_complexity)]
    let (account_store, strategy_store, notification_store, tax_store): (
        Arc<dyn AccountStore>,
        Arc<dyn StrategyStore>,
        Arc<dyn NotificationStore>,
        Arc<dyn TaxStore>,
    ) = match database_pool.as_ref() {
        Some(pool) => (
            Arc::new(PostgresAccountStore::new(pool.clone())),
            Arc::new(PostgresStrategyStore::new(pool.clone())),
            Arc::new(PostgresNotificationStore::new(pool.clone())),
            Arc::new(PostgresTaxStore::new(pool.clone())),
        ),
        None => {
            tracing::warn!(
                "accounts, bots, alerts and crypto history are stored in memory; a restart \
                 will sign every user out and lose all of it. Set ENABLE_DB_PERSISTENCE=true \
                 to keep them."
            );
            (
                Arc::new(InMemoryAccountStore::new()),
                Arc::new(InMemoryStrategyStore::new()),
                Arc::new(InMemoryNotificationStore::new()),
                Arc::new(InMemoryTaxStore::new()),
            )
        }
    };

    let exchange_keys: Arc<dyn CredentialStore> = match database_pool.as_ref() {
        Some(pool) => Arc::new(PostgresCredentialStore::new(pool.clone())),
        None => Arc::new(InMemoryCredentialStore::new()),
    };

    let holdings: Arc<dyn HoldingStore> = match database_pool.as_ref() {
        Some(pool) => Arc::new(PostgresHoldingStore::new(pool.clone())),
        None => Arc::new(InMemoryHoldingStore::new()),
    };

    // Calibration needs history by definition. Without a database there is no
    // scorecard, reported as "no data yet" rather than as a model with no
    // track record -- which would be a claim about the model rather than
    // about the deployment.
    // Real-time crypto. The general provider updates every five to ten
    // seconds, which is too slow for a chart that says it is live, so the
    // catalogue's crypto pairs are streamed from Binance's public ticker --
    // no API key, and a push on every trade.
    let live_prices = Arc::new(aureon_exchange::LivePrices::new());

    let predictions: Arc<dyn PredictionLedger> = match database_pool.as_ref() {
        Some(pool) => Arc::new(PostgresPredictionLedger::new(pool.clone())),
        None => Arc::new(NoopPredictionLedger),
    };

    // Exchange API keys are sealed under a key from configuration. Without one
    // there is nowhere safe to keep a credential, so connecting an exchange
    // refuses -- a missing setting must never quietly downgrade a secret to
    // plaintext at rest.
    let credential_vault: Option<Arc<Vault>> = match std::env::var("AUREON_CREDENTIAL_KEY") {
        Ok(secret) => match Vault::from_secret(&secret) {
            Ok(vault) => Some(Arc::new(vault)),
            Err(error) => {
                tracing::warn!(%error, "AUREON_CREDENTIAL_KEY is unusable; exchange connections are off");
                None
            }
        },
        Err(_) => {
            tracing::info!(
                "exchange connections are off; set AUREON_CREDENTIAL_KEY (32+ characters)                  to allow API keys to be stored sealed. CSV import is unaffected."
            );
            None
        }
    };

    // Wallet scanning needs an explorer key. Without one the endpoints report
    // that plainly rather than failing with an authentication error the user
    // cannot act on. CSV import is unaffected either way.
    let chain_scanner: Option<Arc<dyn ChainScanner>> = match EtherscanScanner::from_env() {
        Some(scanner) => {
            tracing::info!(chains = ?scanner.chains(), "wallet scanning enabled");
            Some(Arc::new(scanner))
        }
        None => {
            tracing::info!(
                "wallet scanning is off; set ETHERSCAN_API_KEY (or BSCSCAN_API_KEY, \
                 BASESCAN_API_KEY, POLYGONSCAN_API_KEY) to enable it."
            );
            None
        }
    };

    // Push is optional. Without a key, alerts are still raised and still land
    // in the inbox -- they simply do not reach a closed app. That is a
    // degraded mode worth having, so a missing key is a notice rather than a
    // startup failure.
    let push = match config.vapid_private_key.as_deref() {
        Some(private) => match VapidKey::from_private_b64(private, &config.vapid_subject) {
            Ok(key) => {
                tracing::info!(public_key = key.public_b64(), "web push enabled");
                Some(Arc::new(PushSender::new(key)))
            }
            Err(error) => {
                // Configured but wrong is a mistake rather than a choice, so
                // this one is loud.
                tracing::error!(
                    error = %error,
                    "VAPID_PRIVATE_KEY is set but unusable; push is off"
                );
                None
            }
        },
        None => {
            tracing::info!(
                "web push is off; alerts will be recorded but not delivered to closed apps. \
                 Set VAPID_PRIVATE_KEY to enable it -- \
                 `cargo run -p aureon-api --bin vapid-keygen` prints a fresh pair."
            );
            None
        }
    };

    Ok(AppState::new(AppStateConfig {
        environment: config.environment,
        market_data,
        symbol_search,
        news_live: config.news_source != "mock",
        database_pool,
        api_key: config.api_key.clone(),
        paper_trading_enabled: config.paper_trading_enabled,
        auto_sync_enabled: config.auto_sync_enabled,
        trading_mode: config.trading_mode,
        live_trading_enabled: config.live_trading_enabled,
        stream_interval_seconds: config.stream_interval_seconds,
        initial_cash: DEFAULT_INITIAL_CASH,
        model_root: config.model_root.clone(),
        account_store,
        strategy_store,
        notification_store,
        push,
        tax_store,
        chain_scanner,
        exchange_keys,
        credential_vault,
        holdings,
        predictions,
        live_prices: live_prices.clone(),
    }))
}

/// The full router: API routes, CORS, tracing, and the embedded UI when this
/// build has one.
pub fn router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    // The UI fallback must come last so it only sees requests no API route
    // claimed; otherwise it would swallow an unknown /api path and answer it
    // with index.html instead of a 404.
    ui::attach(routes::create_routes(state))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
}

/// How often the auto-trading loop runs, from the environment.
///
/// Clamped by the loop itself, so an operator cannot configure a bot that
/// trades every second — that is a way to pay spread quickly rather than a
/// way to trade, and it would hammer a rate-limited upstream.
fn auto_trade_interval() -> u64 {
    std::env::var("AUREON_AUTO_TRADE_INTERVAL_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(autotrader::DEFAULT_INTERVAL_SECONDS)
}

/// Start the live crypto feed over the catalogue's crypto pairs.
///
/// Skipped when the deployment has opted out, and when nothing maps to a
/// Binance book — connecting a socket that subscribes to nothing would look
/// connected while delivering no prices at all.
pub fn spawn_live_prices(prices: Arc<aureon_exchange::LivePrices>) {
    if std::env::var("AUREON_LIVE_CRYPTO")
        .map(|value| value.eq_ignore_ascii_case("false") || value == "0")
        .unwrap_or(false)
    {
        tracing::info!("the live crypto feed is switched off; crypto follows the slower provider");
        return;
    }

    let pairs: Vec<String> = aureon_market::full_catalog()
        .iter()
        .filter(|entry| matches!(entry.id.asset_class, aureon_core::AssetClass::Crypto))
        .filter_map(|entry| aureon_exchange::binance_pair(&entry.id.symbol))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    if pairs.is_empty() {
        tracing::info!("no catalogue crypto pairs map to a Binance book; the live feed is idle");
        return;
    }

    tokio::spawn(aureon_exchange::stream::run(prices, pairs));
}

/// How often closed horizons are scored, from the environment.
fn resolve_interval() -> u64 {
    std::env::var("AUREON_RESOLVE_INTERVAL_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(resolver::DEFAULT_INTERVAL_SECONDS)
}

/// Start the background market-data sync loop, if it is enabled.
pub fn spawn_auto_sync(state: Arc<AppState>, config: &ServerConfig) {
    if !config.auto_sync_enabled {
        return;
    }

    let interval_seconds = config.auto_sync_interval_seconds;
    let sync_limit = config.auto_sync_limit;
    let sync_max_instruments = config.auto_sync_max_instruments;
    let sync_timeframe = config
        .auto_sync_timeframe
        .parse::<Timeframe>()
        .unwrap_or(Timeframe::M5);

    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(interval_seconds.max(10)));
        loop {
            interval.tick().await;
            if let Err(error) = sync_market_universe(
                &state,
                sync_timeframe,
                sync_limit,
                sync_max_instruments,
                "auto_sync",
            )
            .await
            {
                tracing::warn!(error = ?error, "auto sync cycle failed");
            }
        }
    });
}

/// A running server.
///
/// Dropping the handle aborts the server task, which is what an embedding app
/// wants on shutdown — the alternative is a background thread outliving the
/// window that spawned it.
pub struct ServerHandle {
    address: SocketAddr,
    state: Arc<AppState>,
    task: tokio::task::JoinHandle<()>,
}

impl ServerHandle {
    /// Bind and serve in a background task.
    ///
    /// Port 0 binds an ephemeral port; read the real one back from
    /// [`Self::address`]. Embedders should use that rather than a fixed port,
    /// because a fixed port is a crash whenever anything else already holds it.
    pub async fn spawn(config: ServerConfig) -> std::io::Result<Self> {
        let state = build_state(&config)
            .await
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        spawn_auto_sync(state.clone(), &config);
        autotrader::spawn(state.clone(), auto_trade_interval());
        resolver::spawn(state.clone(), resolve_interval());
        spawn_live_prices(state.live_prices.clone());
        spawn_live_prices(state.live_prices.clone());
        autotrader::spawn(state.clone(), auto_trade_interval());

        let requested: SocketAddr =
            format!("{}:{}", config.host, config.port)
                .parse()
                .map_err(|error| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("invalid bind address: {error}"),
                    )
                })?;

        let listener = TcpListener::bind(requested).await?;
        let address = listener.local_addr()?;
        let app = router(state.clone());

        let task = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await {
                tracing::error!(error = %error, "server stopped");
            }
        });

        Ok(Self {
            address,
            state,
            task,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// Base URL a local client should use.
    ///
    /// Always `127.0.0.1`, even when bound to `0.0.0.0`: a client cannot
    /// connect to the wildcard address.
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.address.port())
    }

    pub fn state(&self) -> &Arc<AppState> {
        &self.state
    }

    /// Wait until the server answers, so a caller does not race the bind.
    pub async fn wait_until_ready(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        let url = format!("{}/api/v1/health", self.base_url());
        let client = reqwest::Client::new();

        while tokio::time::Instant::now() < deadline {
            if let Ok(response) = client.get(&url).send().await {
                if response.status().is_success() {
                    return true;
                }
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
        false
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Run the server on the current task until it stops.
///
/// Used by the standalone binary, where there is nothing else to do.
pub async fn serve(config: ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state(&config).await?;
    spawn_auto_sync(state.clone(), &config);
    autotrader::spawn(state.clone(), auto_trade_interval());
    resolver::spawn(state.clone(), resolve_interval());
    spawn_live_prices(state.live_prices.clone());

    let market_data_provider_name = state.market_data.provider_name();
    let app = router(state);

    let address: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    let listener = TcpListener::bind(address).await?;
    let bound = listener.local_addr()?;

    tracing::info!(
        environment = config.environment.as_str(),
        db_enabled = config.enable_db_persistence,
        paper_trading_enabled = config.paper_trading_enabled,
        auto_sync_enabled = config.auto_sync_enabled,
        trading_mode = config.trading_mode.as_str(),
        live_trading_enabled = config.live_trading_enabled,
        news_source = config.news_source,
        model_root = config.model_root,
        market_data_provider = market_data_provider_name,
        embedded_ui = ui::is_embedded(),
        "Aureon Intelligence Engine API running on http://{}",
        bound
    );

    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config that touches nothing external: mock prices, mock news, no
    /// database. Suitable for tests that must not depend on the network.
    fn offline_config() -> ServerConfig {
        let mut config = ServerConfig::offline();
        config.port = 0;
        config
    }

    #[tokio::test]
    async fn spawns_on_an_ephemeral_port_and_serves_health() {
        let handle = ServerHandle::spawn(offline_config())
            .await
            .expect("server should bind");

        assert_ne!(handle.port(), 0, "an ephemeral port should be resolved");
        assert!(
            handle.wait_until_ready(Duration::from_secs(10)).await,
            "server did not become ready"
        );

        let body = reqwest::get(format!("{}/api/v1/health", handle.base_url()))
            .await
            .expect("health should respond")
            .text()
            .await
            .expect("health should have a body");
        assert!(body.contains("healthy"), "unexpected body: {body}");
    }

    #[tokio::test]
    async fn two_servers_can_run_side_by_side() {
        // Ephemeral ports mean launching the desktop app twice does not fail.
        let first = ServerHandle::spawn(offline_config()).await.unwrap();
        let second = ServerHandle::spawn(offline_config()).await.unwrap();
        assert_ne!(first.port(), second.port());
    }

    #[tokio::test]
    async fn unknown_api_paths_still_404() {
        // The UI fallback must not swallow unmatched API routes.
        let handle = ServerHandle::spawn(offline_config()).await.unwrap();
        assert!(handle.wait_until_ready(Duration::from_secs(10)).await);

        let response = reqwest::get(format!("{}/api/v1/does-not-exist", handle.base_url()))
            .await
            .expect("request should complete");
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn dropping_the_handle_stops_the_server() {
        let handle = ServerHandle::spawn(offline_config()).await.unwrap();
        assert!(handle.wait_until_ready(Duration::from_secs(10)).await);
        let url = format!("{}/api/v1/health", handle.base_url());

        drop(handle);
        // Give the abort a moment to take effect.
        tokio::time::sleep(Duration::from_millis(300)).await;

        assert!(
            reqwest::get(&url).await.is_err(),
            "server kept serving after its handle was dropped"
        );
    }
}
