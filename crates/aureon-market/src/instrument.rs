use aureon_core::{AssetClass, InstrumentId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketInstrument {
    pub id: InstrumentId,
    pub display_name: String,
    pub is_active: bool,
}

impl MarketInstrument {
    pub fn new(symbol: &str, asset_class: AssetClass, display_name: &str) -> Self {
        Self {
            id: InstrumentId::new(symbol, asset_class),
            display_name: display_name.to_string(),
            is_active: true,
        }
    }

    pub fn inactive(mut self) -> Self {
        self.is_active = false;
        self
    }

    pub fn with_exchange(mut self, exchange: &str) -> Self {
        self.id = self.id.with_exchange(exchange);
        self
    }
}

pub fn default_market_universe() -> Vec<MarketInstrument> {
    vec![
        MarketInstrument::new("BTCUSD", AssetClass::Crypto, "Bitcoin / US Dollar"),
        MarketInstrument::new("ETHUSD", AssetClass::Crypto, "Ethereum / US Dollar"),
        MarketInstrument::new("AAPL", AssetClass::Stock, "Apple Inc.").with_exchange("NASDAQ"),
        MarketInstrument::new("MSFT", AssetClass::Stock, "Microsoft Corp.").with_exchange("NASDAQ"),
        MarketInstrument::new("NVDA", AssetClass::Stock, "NVIDIA Corp.").with_exchange("NASDAQ"),
        MarketInstrument::new("AMZN", AssetClass::Stock, "Amazon.com Inc.").with_exchange("NASDAQ"),
        MarketInstrument::new("7203", AssetClass::Stock, "Toyota Motor Corp.").with_exchange("TSE"),
        MarketInstrument::new("6758", AssetClass::Stock, "Sony Group Corp.").with_exchange("TSE"),
        MarketInstrument::new("9984", AssetClass::Stock, "SoftBank Group Corp.")
            .with_exchange("TSE"),
        MarketInstrument::new("SPY", AssetClass::Etf, "SPDR S&P 500 ETF Trust")
            .with_exchange("NYSEARCA"),
        MarketInstrument::new("EURUSD", AssetClass::Forex, "Euro / US Dollar"),
        MarketInstrument::new("XAUUSD", AssetClass::Commodity, "Gold / US Dollar"),
        MarketInstrument::new("SPX", AssetClass::Index, "S&P 500 Index").with_exchange("SP"),
    ]
}

#[cfg(test)]
mod tests {
    use super::default_market_universe;

    #[test]
    fn includes_multiple_asset_classes() {
        let instruments = default_market_universe();
        assert!(instruments.len() >= 6);
        assert!(instruments
            .iter()
            .any(|item| item.id.asset_class.to_string() == "crypto"));
        assert!(instruments
            .iter()
            .any(|item| item.id.asset_class.to_string() == "stock"));
    }
}
