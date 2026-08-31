use aureon_account::{AccountService, AccountStore, NotificationStore};
use aureon_core::{AppEnvironment, Candle, Quote, TradingMode};
use aureon_data::PredictionLedger;
use aureon_exchange::{credentials::Vault, store::CredentialStore, LivePrices};
use aureon_market::{MarketDataService, SymbolSearchProvider};
use aureon_ml::CustomModelRegistry;
use aureon_news::LiveFeedClient;
use aureon_notify::PushSender;
use aureon_paper_trading::PaperAccount;
use aureon_portfolio::store::HoldingStore;
use aureon_strategy::{FinancialGoal, StrategyStore};
use aureon_tax::{ChainScanner, TaxStore};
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

/// Model standings and when they were last computed.
#[derive(Clone, Default)]
pub struct CachedSkills {
    pub computed_at: Option<DateTime<Utc>>,
    pub table: aureon_prediction::weighting::SkillTable,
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
    /// Measured model standings, rebuilt on a slow cycle.
    ///
    /// Scoring every model over its whole ledger is a database sweep, and the
    /// answer barely moves between one forecast and the next — a scorecard
    /// changes when a horizon closes, not when a chart is opened.
    pub model_skills: Arc<Mutex<CachedSkills>>,
    /// Bots and installed plugins, scoped to the account that owns them.
    ///
    /// Postgres when persistence is on, memory otherwise. A bot is the kind of
    /// thing a user expects to find on their phone after writing it on a
    /// desktop, so this is a store rather than a process-local map.
    pub strategies: Arc<dyn StrategyStore>,
    /// Saved financial goals, by id.
    pub goals: Arc<Mutex<HashMap<String, FinancialGoal>>>,
    /// Accounts, sessions, and the per-user lists that sync across devices.
    pub accounts: AccountService,
    /// The alert inbox and the devices it is pushed to.
    ///
    /// Persisted when there is a database. An inbox that did not survive a
    /// restart would let a push arrive for an alert the app can no longer
    /// show, which is worse than not notifying at all.
    pub notifications: Arc<dyn NotificationStore>,
    /// Web Push delivery, when a VAPID key is configured. `None` means alerts
    /// are recorded but not pushed — the inbox still works.
    pub push: Option<Arc<PushSender>>,
    /// Crypto transaction history, cost-basis settings, and watched wallets.
    pub tax: Arc<dyn TaxStore>,
    /// Reads wallet history on-chain. `None` when no explorer key is
    /// configured, which the API reports rather than failing on use.
    pub chain_scanner: Option<Arc<dyn ChainScanner>>,
    /// Connected exchange API keys, sealed.
    pub exchange_keys: Arc<dyn CredentialStore>,
    /// What the user actually owns, outside the demo book.
    pub holdings: Arc<dyn HoldingStore>,
    /// Real-time crypto prices, when the live feed is connected.
    ///
    /// Consulted before the general provider for crypto, which updates every
    /// five to ten seconds — too slow for a chart that claims to be live.
    /// Falls back automatically when a quote goes stale.
    pub live_prices: Arc<LivePrices>,
    /// Every forecast served, and how it turned out.
    ///
    /// Not account-scoped: a model's calibration is a property of the model,
    /// and splitting it per user would leave every scorecard permanently
    /// below the sample size needed to say anything.
    pub predictions: Arc<dyn PredictionLedger>,
    /// The key exchange credentials are sealed under.
    ///
    /// `None` when `AUREON_CREDENTIAL_KEY` is unset. Connecting an exchange
    /// then refuses rather than storing a key in the clear -- a missing
    /// setting must not quietly downgrade how a secret is held.
    pub credential_vault: Option<Arc<Vault>>,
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
    /// Where accounts live. Postgres when persistence is on, memory otherwise.
    pub account_store: Arc<dyn AccountStore>,
    /// Where bots live. Follows the same choice as `account_store`.
    pub strategy_store: Arc<dyn StrategyStore>,
    /// Where alerts and push subscriptions live.
    pub notification_store: Arc<dyn NotificationStore>,
    pub push: Option<Arc<PushSender>>,
    pub tax_store: Arc<dyn TaxStore>,
    pub chain_scanner: Option<Arc<dyn ChainScanner>>,
    pub exchange_keys: Arc<dyn CredentialStore>,
    pub credential_vault: Option<Arc<Vault>>,
    pub holdings: Arc<dyn HoldingStore>,
    pub predictions: Arc<dyn PredictionLedger>,
    pub live_prices: Arc<LivePrices>,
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
            model_skills: Arc::new(Mutex::new(CachedSkills::default())),
            strategies: config.strategy_store,
            goals: Arc::new(Mutex::new(HashMap::new())),
            accounts: AccountService::new(config.account_store),
            notifications: config.notification_store,
            push: config.push,
            tax: config.tax_store,
            chain_scanner: config.chain_scanner,
            exchange_keys: config.exchange_keys,
            credential_vault: config.credential_vault,
            holdings: config.holdings,
            predictions: config.predictions,
            live_prices: config.live_prices,
        })
    }
}
