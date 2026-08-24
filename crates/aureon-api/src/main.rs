mod config;
mod error;
mod routes;
mod security;
mod services;
mod state;

use std::{net::SocketAddr, sync::Arc, time::Duration};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use aureon_core::Timeframe;
use aureon_data::{connect, run_migrations, seed_default_market_universe, DatabaseConfig};
use aureon_market::{
    MarketDataService, MockMarketDataProvider, SymbolSearchProvider, YahooFinanceMarketDataProvider,
    YahooSymbolSearchProvider,
};
use aureon_paper_trading::DEFAULT_INITIAL_CASH;

use crate::config::ServerConfig;
use crate::services::sync_market_universe;
use crate::state::{AppState, AppStateConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,aureon_api=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = ServerConfig::from_env();

    // The mock provider is for offline development only; it has no symbol
    // search because there is nothing real to search.
    let (market_data, symbol_search): (MarketDataService, Option<Arc<dyn SymbolSearchProvider>>) =
        match config.market_data_provider.as_str() {
            "mock" => (MarketDataService::new(Arc::new(MockMarketDataProvider)), None),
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
                if let Err(error) = run_migrations(&pool).await {
                    tracing::warn!(error = %error, "failed to run database migrations");
                }
                if let Err(error) = seed_default_market_universe(&pool).await {
                    tracing::warn!(error = %error, "failed to seed default market universe");
                }
                Some(pool)
            }
            Err(error) => {
                tracing::warn!(error = %error, "failed to connect to PostgreSQL, continuing without persistence");
                None
            }
        }
    } else {
        None
    };

    let market_data_provider_name = market_data.provider_name();
    let state = AppState::new(AppStateConfig {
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
    });

    if config.auto_sync_enabled {
        let sync_state = state.clone();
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
                    &sync_state,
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

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let app = routes::create_routes(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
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
        "Aureon Intelligence Engine API running on http://{}",
        addr
    );

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
