use aureon_core::AppEnvironment;
use std::env;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub environment: AppEnvironment,
    pub enable_db_persistence: bool,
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

        Self {
            host,
            port,
            environment,
            enable_db_persistence,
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
