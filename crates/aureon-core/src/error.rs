use thiserror::Error;

#[derive(Error, Debug)]
pub enum AureonCoreError {
    #[error("Invalid financial calculation: {0}")]
    CalculationError(String),

    #[error("Validation failed for {entity}: {reason}")]
    ValidationError {
        entity: &'static str,
        reason: String,
    },

    #[error("Timestamp conversion error: {0}")]
    TimestampError(String),

    #[error("Serialization error: {0}")]
    SerializationError(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, AureonCoreError>;
