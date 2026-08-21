use std::sync::Arc;

use crate::{
    error::{MarketDataError, Result},
    provider::MarketDataProvider,
    request::{HistoricalBarsRequest, HistoricalBarsResponse},
};
use aureon_core::{InstrumentId, Quote};

#[derive(Clone)]
pub struct MarketDataService {
    provider: Arc<dyn MarketDataProvider>,
}

impl MarketDataService {
    pub fn new(provider: Arc<dyn MarketDataProvider>) -> Self {
        Self { provider }
    }

    pub fn provider_name(&self) -> &'static str {
        self.provider.provider_name()
    }

    pub async fn fetch_historical_bars(
        &self,
        request: HistoricalBarsRequest,
    ) -> Result<HistoricalBarsResponse> {
        request.validate()?;

        if !self
            .provider
            .supports_asset_class(request.instrument.asset_class)
        {
            return Err(MarketDataError::UnsupportedAssetClass(
                request.instrument.asset_class.to_string(),
            ));
        }

        let instrument = request.instrument.clone();
        let timeframe = request.timeframe;
        let candles = self.provider.fetch_historical_bars(request).await?;

        Ok(HistoricalBarsResponse {
            instrument,
            timeframe,
            candles,
        })
    }

    pub async fn fetch_quote(&self, instrument: InstrumentId) -> Result<Quote> {
        if !self.provider.supports_asset_class(instrument.asset_class) {
            return Err(MarketDataError::UnsupportedAssetClass(
                instrument.asset_class.to_string(),
            ));
        }

        self.provider.fetch_quote(instrument).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aureon_core::{AssetClass, InstrumentId, Timeframe};
    use chrono::{Duration, Utc};

    use crate::{mock::MockMarketDataProvider, HistoricalBarsRequest};

    use super::MarketDataService;

    #[tokio::test]
    async fn fetches_historical_bars_from_provider() {
        let service = MarketDataService::new(Arc::new(MockMarketDataProvider::default()));
        let end = Utc::now();
        let start = end - Duration::minutes(25);

        let response = service
            .fetch_historical_bars(HistoricalBarsRequest {
                instrument: InstrumentId::new("BTCUSD", AssetClass::Crypto),
                timeframe: Timeframe::M5,
                start,
                end,
                limit: Some(5),
            })
            .await
            .expect("mock response should succeed");

        assert_eq!(response.instrument.symbol, "BTCUSD");
        assert_eq!(response.timeframe, Timeframe::M5);
        assert_eq!(response.candles.len(), 5);
    }

    #[tokio::test]
    async fn fetches_quote_from_provider() {
        let service = MarketDataService::new(Arc::new(MockMarketDataProvider::default()));
        let quote = service
            .fetch_quote(InstrumentId::new("AAPL", AssetClass::Stock))
            .await
            .expect("mock quote should succeed");

        assert!(quote.last_price > rust_decimal::Decimal::ZERO);
        assert!(quote.ask >= quote.bid);
    }
}
