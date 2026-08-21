use thiserror::Error;

#[derive(Debug, Error)]
pub enum DataError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("database migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),

    #[error("invalid record: {0}")]
    InvalidRecord(String),

    #[error("domain conversion failed: {0}")]
    Conversion(String),
}

pub type Result<T> = std::result::Result<T, DataError>;
