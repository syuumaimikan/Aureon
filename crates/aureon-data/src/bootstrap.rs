use aureon_market::default_market_universe;
use sqlx::PgPool;
use tracing::info;

use crate::{
    error::Result, postgres::PostgresInstrumentRepository, repository::InstrumentRepository,
};

pub async fn seed_default_market_universe(pool: &PgPool) -> Result<usize> {
    let instruments = default_market_universe();
    let repository = PostgresInstrumentRepository::new(pool.clone());
    repository.upsert_many(&instruments).await?;

    info!(count = instruments.len(), "Seeded default market universe");
    Ok(instruments.len())
}
