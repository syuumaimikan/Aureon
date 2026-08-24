use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// How an order is executed.
///
/// The two modes share one code path on purpose: a demo fill is priced from
/// the same live quote a real fill would use, so a strategy that works in demo
/// is not silently trading against different data in live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradingMode {
    /// Simulated fills against real market prices. No money moves.
    Demo,
    /// Orders routed to a real broker. Requires explicit opt-in.
    Live,
}

impl Default for TradingMode {
    /// Demo. Anything that forgets to choose must not risk real money.
    fn default() -> Self {
        Self::Demo
    }
}

impl TradingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Demo => "demo",
            Self::Live => "live",
        }
    }

    /// True when a fill in this mode moves real money.
    pub fn is_real_money(&self) -> bool {
        matches!(self, Self::Live)
    }
}

impl fmt::Display for TradingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TradingMode {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "demo" | "paper" | "simulated" | "practice" => Ok(Self::Demo),
            "live" | "real" => Ok(Self::Live),
            _ => Err("unsupported trading mode"),
        }
    }
}

/// Direction of an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeSide {
    Buy,
    Sell,
}

impl TradeSide {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }

    /// +1 for a buy, -1 for a sell. Position quantities are signed, so this is
    /// the multiplier that applies a fill to a position.
    pub fn signum(&self) -> f64 {
        match self {
            Self::Buy => 1.0,
            Self::Sell => -1.0,
        }
    }

    pub fn opposite(&self) -> Self {
        match self {
            Self::Buy => Self::Sell,
            Self::Sell => Self::Buy,
        }
    }
}

impl fmt::Display for TradeSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TradeSide {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "buy" | "long" | "b" => Ok(Self::Buy),
            "sell" | "short" | "s" => Ok(Self::Sell),
            _ => Err("unsupported trade side"),
        }
    }
}

/// Order type. Aureon fills market orders immediately against the live quote;
/// limit and stop orders rest until the demo engine sees a touching price.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    Market,
    Limit,
    Stop,
}

impl OrderType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Market => "market",
            Self::Limit => "limit",
            Self::Stop => "stop",
        }
    }
}

impl fmt::Display for OrderType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OrderType {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "market" | "mkt" => Ok(Self::Market),
            "limit" | "lmt" => Ok(Self::Limit),
            "stop" | "stp" => Ok(Self::Stop),
            _ => Err("unsupported order type"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_demo() {
        assert_eq!(TradingMode::default(), TradingMode::Demo);
        assert!(!TradingMode::default().is_real_money());
    }

    #[test]
    fn parses_mode_aliases() {
        assert_eq!("paper".parse::<TradingMode>().unwrap(), TradingMode::Demo);
        assert_eq!("LIVE".parse::<TradingMode>().unwrap(), TradingMode::Live);
        assert!("unknown".parse::<TradingMode>().is_err());
    }

    #[test]
    fn side_signum_matches_direction() {
        assert_eq!(TradeSide::Buy.signum(), 1.0);
        assert_eq!(TradeSide::Sell.signum(), -1.0);
        assert_eq!(TradeSide::Buy.opposite(), TradeSide::Sell);
    }
}
