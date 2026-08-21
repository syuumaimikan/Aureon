use aureon_core::{AssetClass, Candle, InstrumentId, Quote};
use chrono::{Duration, Utc};
use rust_decimal::Decimal;

use crate::{
    error::{MarketDataError, Result},
    provider::{MarketDataProvider, ProviderFuture},
    request::HistoricalBarsRequest,
};

#[derive(Debug, Default)]
pub struct MockMarketDataProvider;

impl MockMarketDataProvider {
    fn seed_from_symbol(symbol: &str) -> i64 {
        symbol.bytes().map(i64::from).sum::<i64>().max(1)
    }
}

impl MarketDataProvider for MockMarketDataProvider {
    fn provider_name(&self) -> &'static str {
        "mock-market-data"
    }

    fn supports_asset_class(&self, _asset_class: AssetClass) -> bool {
        true
    }

    fn fetch_historical_bars<'a>(
        &'a self,
        request: HistoricalBarsRequest,
    ) -> ProviderFuture<'a, Result<Vec<Candle>>> {
        Box::pin(async move {
            request.validate()?;

            let step = request.timeframe.bar_duration();
            let total_bars = request.limit.unwrap_or(50);
            let max_bars =
                ((request.end - request.start).num_seconds() / step.num_seconds()).max(1) as usize;
            let bars = total_bars.min(max_bars);

            if bars == 0 {
                return Err(MarketDataError::InvalidRequest(
                    "calculated bar count was zero".to_string(),
                ));
            }

            let seed = Self::seed_from_symbol(&request.instrument.symbol);
            let mut candles = Vec::with_capacity(bars);
            let first_timestamp = request.end - Duration::seconds(step.num_seconds() * bars as i64);
            let base_price = Decimal::new(10_000 + seed, 2);

            for index in 0..bars {
                let drift = Decimal::new(((seed + index as i64 * 7) % 300) - 150, 2);
                let open = base_price + drift;
                let close = open + Decimal::new(((index as i64 % 5) - 2) * 12, 2);
                let high = open.max(close) + Decimal::new(18 + (index as i64 % 4), 2);
                let low = open.min(close) - Decimal::new(16 + (index as i64 % 3), 2);
                let volume = Decimal::new(1_000 + seed + index as i64 * 15, 0);
                let timestamp =
                    first_timestamp + Duration::seconds(step.num_seconds() * index as i64);

                candles.push(Candle {
                    timestamp,
                    open,
                    high,
                    low,
                    close,
                    volume,
                });
            }

            Ok(candles)
        })
    }

    fn fetch_quote<'a>(&'a self, instrument: InstrumentId) -> ProviderFuture<'a, Result<Quote>> {
        Box::pin(async move {
            let seed = Self::seed_from_symbol(&instrument.symbol) as f64;
            let last_price = 100.0 + (seed % 500.0);
            Ok(Quote {
                timestamp: Utc::now(),
                bid: Decimal::from_str_exact(&format!("{:.4}", last_price - 0.05))
                    .unwrap_or(Decimal::ZERO),
                ask: Decimal::from_str_exact(&format!("{:.4}", last_price + 0.05))
                    .unwrap_or(Decimal::ZERO),
                last_price: Decimal::from_str_exact(&format!("{last_price:.4}"))
                    .unwrap_or(Decimal::ZERO),
                volume_24h: Some(Decimal::new(1_000_000 + seed as i64, 0)),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use aureon_core::{AssetClass, InstrumentId, Timeframe};
    use chrono::{Duration, Utc};

    use crate::{provider::MarketDataProvider, request::HistoricalBarsRequest};

    use super::MockMarketDataProvider;

    #[tokio::test]
    async fn generates_requested_number_of_bars() {
        let provider = MockMarketDataProvider;
        let end = Utc::now();
        let start = end - Duration::minutes(30);

        let candles = provider
            .fetch_historical_bars(HistoricalBarsRequest {
                instrument: InstrumentId::new("ETHUSD", AssetClass::Crypto),
                timeframe: Timeframe::M5,
                start,
                end,
                limit: Some(6),
            })
            .await
            .expect("mock provider should succeed");

        assert_eq!(candles.len(), 6);
    }
}
