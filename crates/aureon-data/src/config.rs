use aureon_core::AppEnvironment;
use std::env;

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    pub url: String,
    pub max_connections: u32,
    pub environment: AppEnvironment,
}

impl DatabaseConfig {
    pub fn from_env() -> Self {
        dotenvy::dotenv().ok();

        let environment = env::var("APP_ENV")
            .ok()
            .or_else(|| env::var("AUREON_ENV").ok())
            .and_then(|value| value.parse().ok())
            .unwrap_or_default();

        let url = env::var("DATABASE_URL").unwrap_or_else(|_| {
            "postgres://aureon:aureon_secret@localhost:5432/aureon_db".to_string()
        });

        let max_connections = env::var("DATABASE_MAX_CONNECTIONS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(10);

        Self {
            url,
            max_connections,
            environment,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DatabaseConfig;

    #[test]
    fn loads_default_database_config() {
        let config = DatabaseConfig::from_env();
        assert!(config.url.starts_with("postgres://"));
        assert!(config.max_connections > 0);
    }
}
