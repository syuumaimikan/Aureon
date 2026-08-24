use aureon_core::{AppEnvironment, Candle, Quote, TradingMode};
use aureon_market::{MarketDataService, SymbolSearchProvider};
use aureon_account::{AccountService, Alert, InMemoryAccountStore};
use aureon_ml::CustomModelRegistry;
use aureon_news::LiveFeedClient;
use aureon_paper_trading::PaperAccount;
use aureon_strategy::{FinancialGoal, Strategy};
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

/// A cached news briefing. News moves far slower than price, so it is cached
/// for minutes rather than seconds — and the upstream feeds rate-limit.
#[derive(Clone)]
pub struct CachedBriefing {
    pub fetched_at: DateTime<Utc>,
    pub briefing: aureon_news::SymbolNewsBriefing,
}

#[derive(Clone)]
pub struct AppState {
    pub app_name: &'static str,
    pub start_time: DateTime<Utc>,
    pub version: &'static str,
    pub environment: AppEnvironment,
    pub market_data: MarketDataService,
    /// Resolves tickers outside the bundled catalog. `None` when the deployment
    /// runs fully offline.
    pub symbol_search: Option<Arc<dyn SymbolSearchProvider>>,
    pub news_client: LiveFeedClient,
    /// Models the user trained themselves, loaded lazily from disk.
    pub custom_models: CustomModelRegistry,
    /// False when `NEWS_SOURCE=mock`; the API then serves the bundled sample.
    pub news_live: bool,
    pub database_pool: Option<PgPool>,
    pub api_key: Option<String>,
    pub paper_trading_enabled: bool,
    pub auto_sync_enabled: bool,
    /// Mode orders execute in. Demo unless live routing is enabled.
    pub trading_mode: TradingMode,
    /// Whether the deployment is allowed to route real orders at all.
    pub live_trading_enabled: bool,
    pub stream_interval_seconds: u64,
    pub paper_account_id: &'static str,
    pub paper_account: Arc<Mutex<PaperAccount>>,
    pub candle_cache: Arc<Mutex<HashMap<String, CachedCandles>>>,
    pub quote_cache: Arc<Mutex<HashMap<String, CachedQuote>>>,
    pub news_cache: Arc<Mutex<HashMap<String, CachedBriefing>>>,
    /// Bots the user saved, by id.
    ///
    /// In memory for now: these belong to an account, and accounts are not
    /// built yet. Persisting them per-process would create data that silently
    /// belongs to whoever happens to be using the machine.
    pub strategies: Arc<Mutex<HashMap<String, Strategy>>>,
    /// Saved financial goals, by id.
    pub goals: Arc<Mutex<HashMap<String, FinancialGoal>>>,
    /// Accounts, sessions, and the per-user lists that sync across devices.
    pub accounts: AccountService,
    /// Raised alerts per account, newest first.
    pub alerts: Arc<Mutex<HashMap<uuid::Uuid, Vec<Alert>>>>,
}

/// Everything `AppState::new` needs, grouped so the constructor does not take
/// a dozen positional arguments.
pub struct AppStateConfig {
    pub environment: AppEnvironment,
    pub market_data: MarketDataService,
    pub symbol_search: Option<Arc<dyn SymbolSearchProvider>>,
    pub news_live: bool,
    pub database_pool: Option<PgPool>,
    pub api_key: Option<String>,
    pub paper_trading_enabled: bool,
    pub auto_sync_enabled: bool,
    pub trading_mode: TradingMode,
    pub live_trading_enabled: bool,
    pub stream_interval_seconds: u64,
    pub initial_cash: f64,
    /// Directory trained models are read from.
    pub model_root: String,
}

impl AppState {
    pub fn new(config: AppStateConfig) -> Arc<Self> {
        Arc::new(Self {
            app_name: "Aureon API",
            start_time: Utc::now(),
            version: env!("CARGO_PKG_VERSION"),
            environment: config.environment,
            market_data: config.market_data,
            symbol_search: config.symbol_search,
            news_client: LiveFeedClient::new(),
            custom_models: CustomModelRegistry::new(config.model_root),
            news_live: config.news_live,
            database_pool: config.database_pool,
            api_key: config.api_key,
            paper_trading_enabled: config.paper_trading_enabled,
            auto_sync_enabled: config.auto_sync_enabled,
            trading_mode: config.trading_mode,
            live_trading_enabled: config.live_trading_enabled,
            stream_interval_seconds: config.stream_interval_seconds,
            paper_account_id: "default-paper-account",
            paper_account: Arc::new(Mutex::new(PaperAccount::new(config.initial_cash))),
            candle_cache: Arc::new(Mutex::new(HashMap::new())),
            quote_cache: Arc::new(Mutex::new(HashMap::new())),
            news_cache: Arc::new(Mutex::new(HashMap::new())),
            strategies: Arc::new(Mutex::new(HashMap::new())),
            goals: Arc::new(Mutex::new(HashMap::new())),
            // In memory unless a database is configured. Persisting accounts
            // is what makes a phone and a desktop see the same lists across
            // restarts, so this is the piece to swap first.
            accounts: AccountService::new(Arc::new(InMemoryAccountStore::new())),
            alerts: Arc::new(Mutex::new(HashMap::new())),
        })
    }
}
