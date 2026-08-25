//! Market ingestion interfaces and provider integrations.

pub mod chain;
pub mod error;
pub mod instrument;
pub mod mock;
pub mod provider;
pub mod request;
pub mod search;
pub mod service;
pub mod universe;
pub mod yahoo;

pub use chain::EtherscanScanner;
pub use error::{MarketDataError, Result};
pub use instrument::{default_market_universe, MarketInstrument};
pub use mock::MockMarketDataProvider;
pub use provider::{MarketDataProvider, ProviderFuture};
pub use request::{HistoricalBarsRequest, HistoricalBarsResponse};
pub use search::{
    instrument_from_provider_symbol, provider_symbol_for, resolve_symbols,
    resolve_symbols_in_sector, SymbolSearchProvider, SymbolSearchResult, YahooSymbolSearchProvider,
};
pub use service::MarketDataService;
pub use universe::{
    catalog_as_market_instruments, catalog_for_venue, find_symbol, full_catalog, search_catalog,
    search_catalog_in_sector, sectors, CatalogEntry, MarketVenue,
};
pub use yahoo::YahooFinanceMarketDataProvider;

pub fn market_subsystem_ready() -> bool {
    true
}
