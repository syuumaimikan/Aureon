use aureon_data::{connect, run_migrations, seed_default_market_universe, DatabaseConfig};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,aureon_data=debug".into()),
        )
        .init();

    let config = DatabaseConfig::from_env();
    let pool = connect(&config).await?;
    run_migrations(&pool).await?;

    let seeded = seed_default_market_universe(&pool).await?;
    tracing::info!(seeded, "Default market universe is ready");

    Ok(())
}
