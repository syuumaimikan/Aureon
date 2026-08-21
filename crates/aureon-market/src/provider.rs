use std::{future::Future, pin::Pin};

use aureon_core::{AssetClass, Candle, InstrumentId, Quote};

use crate::{error::Result, request::HistoricalBarsRequest};

pub type ProviderFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait MarketDataProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;

    fn supports_asset_class(&self, asset_class: AssetClass) -> bool;

    fn fetch_historical_bars<'a>(
        &'a self,
        request: HistoricalBarsRequest,
    ) -> ProviderFuture<'a, Result<Vec<Candle>>>;

    fn fetch_quote<'a>(&'a self, instrument: InstrumentId) -> ProviderFuture<'a, Result<Quote>>;
}
