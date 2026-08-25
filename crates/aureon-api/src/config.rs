use aureon_core::{AppEnvironment, TradingMode};
use std::env;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub environment: AppEnvironment,
    pub enable_db_persistence: bool,
    /// VAPID private key, base64url. Absent means push is off and alerts are
    /// recorded but not delivered — the inbox still works.
    pub vapid_private_key: Option<String>,
    /// Contact for the push service operator, `mailto:` or `https:`.
    pub vapid_subject: String,
    pub paper_trading_enabled: bool,
    pub auto_sync_enabled: bool,
    pub auto_sync_interval_seconds: u64,
    pub auto_sync_timeframe: String,
    pub auto_sync_limit: usize,
    pub auto_sync_max_instruments: usize,
    pub api_key: Option<String>,
    pub market_data_provider: String,
    pub market_data_base_url: Option<String>,
    pub cors_origins: Vec<String>,
    /// Mode the demo/live toggle starts in. Always `demo` unless live trading
    /// is explicitly enabled below.
    pub trading_mode: TradingMode,
    /// Real-money routing. Off unless `ENABLE_LIVE_TRADING` is set *and* a
    /// broker credential is present.
    pub live_trading_enabled: bool,
    /// `live` pulls real RSS and social feeds; `mock` uses the bundled sample.
    pub news_source: String,
    /// Seconds between quote pushes on the realtime websocket.
    pub stream_interval_seconds: u64,
    /// Where `aureon-train` writes models and the API reads them.
    pub model_root: String,
}

impl ServerConfig {
    pub fn from_env() -> Self {
        dotenvy::dotenv().ok();

        let host = env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
        let port = env::var("PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(8080);
        let environment = env::var("APP_ENV")
            .ok()
            .or_else(|| env::var("AUREON_ENV").ok())
            .and_then(|value| value.parse().ok())
            .unwrap_or_default();
        let enable_db_persistence = env_bool("ENABLE_DB_PERSISTENCE", false);
        let vapid_private_key = std::env::var("VAPID_PRIVATE_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let vapid_subject =
            std::env::var("VAPID_SUBJECT").unwrap_or_else(|_| "mailto:admin@localhost".to_string());
        let paper_trading_enabled = env_bool("ENABLE_PAPER_TRADING", true);
        let auto_sync_enabled = env_bool("ENABLE_AUTO_SYNC", false);
        let auto_sync_interval_seconds = env::var("AUTO_SYNC_INTERVAL_SECONDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(300);
        let auto_sync_timeframe =
            env::var("AUTO_SYNC_TIMEFRAME").unwrap_or_else(|_| "m5".to_string());
        let auto_sync_limit = env::var("AUTO_SYNC_LIMIT")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(200);
        let auto_sync_max_instruments = env::var("AUTO_SYNC_MAX_INSTRUMENTS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(5);
        let api_key = env::var("AUREON_API_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let market_data_provider = env::var("MARKET_DATA_PROVIDER")
            .unwrap_or_else(|_| "yahoo".to_string())
            .trim()
            .to_ascii_lowercase();
        let market_data_base_url = env::var("MARKET_DATA_BASE_URL")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let cors_origins = env::var("AUREON_CORS_ORIGINS")
            .ok()
            .map(|value| {
                value
                    .split(',')
                    .map(|item| item.trim().to_string())
                    .filter(|item| !item.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        // Live trading needs two independent switches plus a broker
        // credential. One stray env var must never be enough to move real
        // money.
        let live_trading_requested = env_bool("ENABLE_LIVE_TRADING", false);
        let broker_credential_present = env::var("AUREON_BROKER_API_KEY")
            .ok()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false);
        let live_trading_enabled = live_trading_requested && broker_credential_present;
        if live_trading_requested && !live_trading_enabled {
            tracing::warn!(
                "ENABLE_LIVE_TRADING is set but AUREON_BROKER_API_KEY is missing; staying in demo mode"
            );
        }

        let requested_mode = env::var("TRADING_MODE")
            .ok()
            .and_then(|value| value.parse::<TradingMode>().ok())
            .unwrap_or_default();
        let trading_mode = if requested_mode.is_real_money() && !live_trading_enabled {
            tracing::warn!("TRADING_MODE=live requested without live trading enabled; using demo");
            TradingMode::Demo
        } else {
            requested_mode
        };

        let news_source = env::var("NEWS_SOURCE")
            .unwrap_or_else(|_| "live".to_string())
            .trim()
            .to_ascii_lowercase();
        let model_root = env::var("AUREON_MODEL_ROOT").unwrap_or_else(|_| "ai/models".to_string());
        let stream_interval_seconds = env::var("STREAM_INTERVAL_SECONDS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(5)
            .clamp(1, 60);

        Self {
            host,
            port,
            environment,
            enable_db_persistence,
            vapid_private_key,
            vapid_subject,
            paper_trading_enabled,
            auto_sync_enabled,
            auto_sync_interval_seconds,
            auto_sync_timeframe,
            auto_sync_limit,
            auto_sync_max_instruments,
            api_key,
            market_data_provider,
            market_data_base_url,
            cors_origins,
            trading_mode,
            live_trading_enabled,
            news_source,
            stream_interval_seconds,
            model_root,
        }
    }
}

impl ServerConfig {
    /// Override the bind port. Port 0 asks the OS for an ephemeral one, which
    /// is what an embedding app should use — a fixed port is a crash whenever
    /// anything else already holds it.
    pub fn with_port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// A configuration that touches nothing external: mock prices, mock news,
    /// no database, no auth. Used by tests and by the desktop app's offline
    /// mode.
    pub fn offline() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 0,
            environment: AppEnvironment::Test,
            enable_db_persistence: false,
            vapid_private_key: None,
            vapid_subject: "mailto:admin@localhost".to_string(),
            paper_trading_enabled: true,
            auto_sync_enabled: false,
            auto_sync_interval_seconds: 300,
            auto_sync_timeframe: "m5".to_string(),
            auto_sync_limit: 200,
            auto_sync_max_instruments: 5,
            api_key: None,
            market_data_provider: "mock".to_string(),
            market_data_base_url: None,
            cors_origins: Vec::new(),
            trading_mode: TradingMode::Demo,
            live_trading_enabled: false,
            news_source: "mock".to_string(),
            stream_interval_seconds: 5,
            model_root: "ai/models".to_string(),
        }
    }
}

fn env_bool(key: &str, default: bool) -> bool {
    env::var(key)
        .ok()
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(default)
}
