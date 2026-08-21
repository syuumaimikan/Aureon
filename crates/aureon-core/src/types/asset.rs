use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AssetClass {
    Stock,
    Crypto,
    Etf,
    Forex,
    Commodity,
    Index,
}

impl AssetClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Crypto => "crypto",
            Self::Etf => "etf",
            Self::Forex => "forex",
            Self::Commodity => "commodity",
            Self::Index => "index",
        }
    }
}

impl fmt::Display for AssetClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AssetClass {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "stock" | "stocks" | "equity" | "equities" => Ok(Self::Stock),
            "crypto" | "cryptocurrency" | "cryptocurrencies" => Ok(Self::Crypto),
            "etf" | "etfs" => Ok(Self::Etf),
            "forex" | "fx" => Ok(Self::Forex),
            "commodity" | "commodities" => Ok(Self::Commodity),
            "index" | "indices" => Ok(Self::Index),
            _ => Err("unsupported asset class"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InstrumentId {
    pub symbol: String,
    pub asset_class: AssetClass,
    pub exchange: Option<String>,
}

pub const SUPPORTED_ASSET_CLASSES: [AssetClass; 6] = [
    AssetClass::Stock,
    AssetClass::Crypto,
    AssetClass::Etf,
    AssetClass::Forex,
    AssetClass::Commodity,
    AssetClass::Index,
];

impl InstrumentId {
    pub fn new(symbol: impl Into<String>, asset_class: AssetClass) -> Self {
        Self {
            symbol: symbol.into().to_uppercase(),
            asset_class,
            exchange: None,
        }
    }

    pub fn with_exchange(mut self, exchange: impl Into<String>) -> Self {
        self.exchange = Some(exchange.into().to_uppercase());
        self
    }
}
