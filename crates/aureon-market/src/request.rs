use aureon_core::{Candle, InstrumentId, Timeframe};
use chrono::{DateTime, Utc};

use crate::error::{MarketDataError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalBarsRequest {
    pub instrument: InstrumentId,
    pub timeframe: Timeframe,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub limit: Option<usize>,
}

impl HistoricalBarsRequest {
    pub fn validate(&self) -> Result<()> {
        if self.start >= self.end {
            return Err(MarketDataError::InvalidRequest(
                "start timestamp must be earlier than end timestamp".to_string(),
            ));
        }

        if matches!(self.limit, Some(0)) {
            return Err(MarketDataError::InvalidRequest(
                "limit must be greater than zero when provided".to_string(),
            ));
        }

        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoricalBarsResponse {
    pub instrument: InstrumentId,
    pub timeframe: Timeframe,
    pub candles: Vec<Candle>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use aureon_core::AssetClass;
    use chrono::Duration;

    #[test]
    fn validates_historical_request() {
        let start = Utc::now();
        let end = start + Duration::minutes(5);
        let request = HistoricalBarsRequest {
            instrument: InstrumentId::new("BTCUSD", AssetClass::Crypto),
            timeframe: Timeframe::M5,
            start,
            end,
            limit: Some(100),
        };

        assert!(request.validate().is_ok());
    }

    #[test]
    fn rejects_invalid_time_range() {
        let start = Utc::now();
        let request = HistoricalBarsRequest {
            instrument: InstrumentId::new("AAPL", AssetClass::Stock),
            timeframe: Timeframe::D1,
            start,
            end: start,
            limit: Some(10),
        };

        assert!(matches!(
            request.validate(),
            Err(MarketDataError::InvalidRequest(_))
        ));
    }

    #[test]
    fn rejects_zero_limit() {
        let start = Utc::now();
        let request = HistoricalBarsRequest {
            instrument: InstrumentId::new("SPY", AssetClass::Etf),
            timeframe: Timeframe::H1,
            start,
            end: start + Duration::hours(1),
            limit: Some(0),
        };

        assert!(matches!(
            request.validate(),
            Err(MarketDataError::InvalidRequest(_))
        ));
    }
}
