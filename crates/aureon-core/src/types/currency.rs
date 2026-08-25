//! What currency a price is quoted in.
//!
//! # Why this exists at all
//!
//! An account holds one currency. An instrument is quoted in whatever its
//! exchange quotes in. Without something to tell them apart, a ¥1,000,000
//! account buying a $310 share spends ¥310 of its balance and books a
//! position worth ¥310 — a nine-thousandfold error that shows up as profit,
//! not as a crash. Nothing downstream would flag it, because every number
//! involved is individually plausible.
//!
//! So the currency is derived from the exchange rather than assumed, and the
//! conversion happens once, at the boundary where an order is priced. Below
//! that boundary the paper-trading engine is single-currency by construction:
//! everything it touches is already in the account's currency.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use super::asset::{AssetClass, InstrumentId};

/// The currencies this build can price in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    Jpy,
    Usd,
    Eur,
    Gbp,
    Aud,
    Cad,
    Krw,
    Hkd,
    Chf,
}

impl Currency {
    pub fn code(self) -> &'static str {
        match self {
            Self::Jpy => "JPY",
            Self::Usd => "USD",
            Self::Eur => "EUR",
            Self::Gbp => "GBP",
            Self::Aud => "AUD",
            Self::Cad => "CAD",
            Self::Krw => "KRW",
            Self::Hkd => "HKD",
            Self::Chf => "CHF",
        }
    }

    /// How many minor units the currency divides into, as decimal places.
    ///
    /// Yen and won have none. Rounding a yen amount to two decimals produces
    /// figures no statement will ever match.
    pub fn decimals(self) -> u32 {
        match self {
            Self::Jpy | Self::Krw => 0,
            _ => 2,
        }
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl FromStr for Currency {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_uppercase().as_str() {
            "JPY" | "¥" | "YEN" => Ok(Self::Jpy),
            "USD" | "$" => Ok(Self::Usd),
            "EUR" => Ok(Self::Eur),
            "GBP" => Ok(Self::Gbp),
            "AUD" => Ok(Self::Aud),
            "CAD" => Ok(Self::Cad),
            "KRW" => Ok(Self::Krw),
            "HKD" => Ok(Self::Hkd),
            "CHF" => Ok(Self::Chf),
            other => Err(format!("'{other}' is not a currency this build prices in")),
        }
    }
}

/// The currency an exchange quotes in.
///
/// `None` for an exchange this does not recognise. That is deliberately not
/// "assume USD": guessing wrong is exactly the silent-wrong-number failure
/// this module exists to prevent, so an unknown venue is reported rather than
/// defaulted.
pub fn currency_for_exchange(exchange: &str) -> Option<Currency> {
    match exchange.trim().to_uppercase().as_str() {
        "TSE" | "TYO" | "JPX" | "TOKYO" | "T" => Some(Currency::Jpy),
        "NASDAQ" | "NYSE" | "AMEX" | "ARCA" | "BATS" | "US" | "OTC" => Some(Currency::Usd),
        "LSE" | "LON" => Some(Currency::Gbp),
        "XETRA" | "FRA" | "EPA" | "AMS" | "MIL" | "BME" => Some(Currency::Eur),
        "ASX" => Some(Currency::Aud),
        "TSX" | "TSXV" => Some(Currency::Cad),
        "KRX" | "KOSPI" | "KOSDAQ" => Some(Currency::Krw),
        "HKEX" | "HKG" | "SEHK" => Some(Currency::Hkd),
        "SIX" | "SWX" => Some(Currency::Chf),
        _ => None,
    }
}

/// The currency an instrument's price is quoted in.
///
/// Crypto has no exchange in this model and is quoted against the pair's own
/// quote asset, so the symbol's suffix decides. `BTCJPY` really is yen.
pub fn currency_for_instrument(instrument: &InstrumentId) -> Option<Currency> {
    if matches!(instrument.asset_class, AssetClass::Crypto) {
        let symbol = instrument.symbol.to_uppercase();
        // Longest first, so `USDT` is not read as `USD` with a stray T.
        for quote in [
            "USDT", "USDC", "JPY", "USD", "EUR", "GBP", "KRW", "AUD", "CAD",
        ] {
            if symbol.ends_with(quote) {
                // Stablecoins are priced as their peg. Saying so out loud
                // because it is an assumption, not a fact: USDT is not USD,
                // it has merely never been far from it.
                return match quote {
                    "USDT" | "USDC" => Some(Currency::Usd),
                    other => other.parse().ok(),
                };
            }
        }
        return None;
    }

    instrument
        .exchange
        .as_deref()
        .and_then(currency_for_exchange)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instrument(symbol: &str, class: AssetClass, exchange: Option<&str>) -> InstrumentId {
        InstrumentId {
            symbol: symbol.to_string(),
            asset_class: class,
            exchange: exchange.map(str::to_string),
        }
    }

    #[test]
    fn a_tokyo_listing_is_priced_in_yen() {
        assert_eq!(
            currency_for_instrument(&instrument("7203", AssetClass::Stock, Some("TSE"))),
            Some(Currency::Jpy)
        );
    }

    #[test]
    fn a_us_listing_is_priced_in_dollars() {
        assert_eq!(
            currency_for_instrument(&instrument("AAPL", AssetClass::Stock, Some("NASDAQ"))),
            Some(Currency::Usd)
        );
    }

    #[test]
    fn an_unknown_exchange_is_reported_rather_than_assumed_to_be_dollars() {
        // Guessing is the failure this module exists to prevent: a wrong
        // currency shows up as profit, not as an error.
        assert_eq!(
            currency_for_instrument(&instrument("XYZ", AssetClass::Stock, Some("MOON"))),
            None
        );
        assert_eq!(
            currency_for_instrument(&instrument("XYZ", AssetClass::Stock, None)),
            None
        );
    }

    #[test]
    fn a_crypto_pair_is_priced_in_its_quote_asset() {
        assert_eq!(
            currency_for_instrument(&instrument("BTCJPY", AssetClass::Crypto, None)),
            Some(Currency::Jpy)
        );
        assert_eq!(
            currency_for_instrument(&instrument("BTCUSD", AssetClass::Crypto, None)),
            Some(Currency::Usd)
        );
    }

    #[test]
    fn usdt_is_not_mistaken_for_usd_with_a_trailing_t() {
        // `BTCUSDT` split on `USD` would leave `BTCUS` + `DT`, and the pair
        // would be unrecognised.
        assert_eq!(
            currency_for_instrument(&instrument("BTCUSDT", AssetClass::Crypto, None)),
            Some(Currency::Usd)
        );
    }

    #[test]
    fn yen_has_no_minor_unit() {
        // Two decimals on a yen figure produces numbers no statement matches.
        assert_eq!(Currency::Jpy.decimals(), 0);
        assert_eq!(Currency::Krw.decimals(), 0);
        assert_eq!(Currency::Usd.decimals(), 2);
    }

    #[test]
    fn a_currency_round_trips_through_its_code() {
        for currency in [
            Currency::Jpy,
            Currency::Usd,
            Currency::Eur,
            Currency::Gbp,
            Currency::Aud,
            Currency::Cad,
            Currency::Krw,
            Currency::Hkd,
            Currency::Chf,
        ] {
            assert_eq!(currency.code().parse::<Currency>(), Ok(currency));
        }
    }

    #[test]
    fn an_unknown_code_is_refused_rather_than_defaulted() {
        assert!("XBT".parse::<Currency>().is_err());
        assert!("".parse::<Currency>().is_err());
    }

    #[test]
    fn a_currency_serialises_as_its_code() {
        // The wire format is the ISO code, not `{"Jpy":null}`.
        assert_eq!(serde_json::to_string(&Currency::Jpy).unwrap(), "\"JPY\"");
    }
}
