use thiserror::Error;

#[derive(Debug, Error)]
pub enum MlError {
    #[error("not enough data to train or predict: {0}")]
    InsufficientData(String),

    #[error("tensor error: {0}")]
    Tensor(String),

    #[error("model record error: {0}")]
    Record(String),

    #[error("io error: {0}")]
    Io(String),

    #[error("no trained model available for {0}")]
    ModelNotFound(String),

    #[error("trained model is incompatible: {0}")]
    IncompatibleModel(String),

    #[error("invalid training recipe: {0}")]
    InvalidRecipe(String),
}

pub type Result<T> = std::result::Result<T, MlError>;
