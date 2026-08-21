use aureon_core::{AppEnvironment, Candle, Quote};
use aureon_market::MarketDataService;
use aureon_paper_trading::PaperAccount;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct CachedCandles {
    pub fetched_at: DateTime<Utc>,
    pub source: String,
    pub candles: Vec<Candle>,
}

#[derive(Clone)]
pub struct CachedQuote {
    pub fetched_at: DateTime<Utc>,
    pub source: String,
    pub quote: Quote,
}

#[derive(Clone)]
pub struct AppState {
    pub app_name: &'static str,
    pub start_time: DateTime<Utc>,
    pub version: &'static str,
    pub environment: AppEnvironment,
    pub market_data: MarketDataService,
    pub database_pool: Option<PgPool>,
    pub api_key: Option<String>,
    pub paper_trading_enabled: bool,
    pub auto_sync_enabled: bool,
    pub paper_account_id: &'static str,
    pub paper_account: Arc<Mutex<PaperAccount>>,
    pub candle_cache: Arc<Mutex<HashMap<String, CachedCandles>>>,
    pub quote_cache: Arc<Mutex<HashMap<String, CachedQuote>>>,
}

impl AppState {
    pub fn new(
        environment: AppEnvironment,
        market_data: MarketDataService,
        database_pool: Option<PgPool>,
        api_key: Option<String>,
        paper_trading_enabled: bool,
        auto_sync_enabled: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            app_name: "Aureon API",
            start_time: Utc::now(),
            version: env!("CARGO_PKG_VERSION"),
            environment,
            market_data,
            database_pool,
            api_key,
            paper_trading_enabled,
            auto_sync_enabled,
            paper_account_id: "default-paper-account",
            paper_account: Arc::new(Mutex::new(PaperAccount::new(100_000.0))),
            candle_cache: Arc::new(Mutex::new(HashMap::new())),
            quote_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }
}
