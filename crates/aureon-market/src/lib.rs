//! Market ingestion interfaces and provider integrations.

pub mod error;
pub mod instrument;
pub mod mock;
pub mod provider;
pub mod request;
pub mod service;
pub mod yahoo;

pub use error::{MarketDataError, Result};
pub use instrument::{default_market_universe, MarketInstrument};
pub use mock::MockMarketDataProvider;
pub use provider::{MarketDataProvider, ProviderFuture};
pub use request::{HistoricalBarsRequest, HistoricalBarsResponse};
pub use service::MarketDataService;
pub use yahoo::YahooFinanceMarketDataProvider;

pub fn market_subsystem_ready() -> bool {
    true
}
