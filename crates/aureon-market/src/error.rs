use thiserror::Error;

#[derive(Debug, Error)]
pub enum MarketDataError {
    #[error("invalid historical data request: {0}")]
    InvalidRequest(String),

    #[error("asset class is not supported by provider: {0}")]
    UnsupportedAssetClass(String),

    #[error("market data provider error: {0}")]
    Provider(String),
}

pub type Result<T> = std::result::Result<T, MarketDataError>;
