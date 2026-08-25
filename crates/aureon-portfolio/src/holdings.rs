//! What someone actually owns, outside the demo book.
//!
//! # Why this is separate from the paper account
//!
//! A paper account is a simulation the platform controls end to end: it knows
//! every fill because it made them. A real holding is a claim about the
//! outside world that the platform is being *told*, and it cannot verify.
//!
//! Keeping them in different types means no code path can accidentally treat
//! one as the other, and it makes the honest thing easy: a real holding
//! records where the figure came from, so a number the user typed is never
//! presented with the same authority as one a broker confirmed.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Where a holding's figures came from.
///
/// Recorded rather than inferred, because "you told us" and "your broker told
/// us" deserve different confidence and the user should be able to see which
/// is which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HoldingSource {
    /// The user typed it in.
    #[default]
    Manual,
    /// Synced from a connected exchange.
    Exchange,
    /// Synced from a connected broker.
    Broker,
}

impl HoldingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Exchange => "exchange",
            Self::Broker => "broker",
        }
    }
}

impl std::str::FromStr for HoldingSource {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_lowercase().as_str() {
            "manual" => Ok(Self::Manual),
            "exchange" => Ok(Self::Exchange),
            "broker" => Ok(Self::Broker),
            other => Err(format!("'{other}' is not a holding source")),
        }
    }
}

/// One line in the real book.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Holding {
    pub id: String,
    pub symbol: String,
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
    pub quantity: f64,
    /// What was paid per unit, in `currency`.
    pub average_price: f64,
    /// The currency `average_price` is expressed in.
    ///
    /// Stored per holding rather than assumed from the exchange: someone may
    /// have bought a US listing through a JPY-settled account and know their
    /// cost in yen. Guessing would restate their cost basis.
    pub currency: String,
    /// When it was bought. Dates, not times — nobody remembers the minute,
    /// and pretending to would make the record look more precise than it is.
    pub acquired_at: DateTime<Utc>,
    #[serde(default)]
    pub source: HoldingSource,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub updated_at: DateTime<Utc>,
}

/// A dividend or distribution that was actually paid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dividend {
    pub id: String,
    pub symbol: String,
    /// Gross amount, before tax withheld.
    pub amount: f64,
    /// Tax withheld at source, when known. Kept apart from the gross so the
    /// net is derived rather than stored — a stored net and a stored gross
    /// can disagree, and then neither can be trusted.
    #[serde(default)]
    pub tax_withheld: f64,
    pub currency: String,
    pub paid_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Dividend {
    /// What actually arrived.
    pub fn net(&self) -> f64 {
        self.amount - self.tax_withheld
    }
}

/// What is wrong with a holding a user submitted.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum HoldingError {
    #[error("a symbol is required")]
    MissingSymbol,
    #[error("quantity must be greater than zero; use a sale to reduce a position")]
    NonPositiveQuantity,
    #[error("the average price cannot be negative")]
    NegativePrice,
    #[error("that purchase date is in the future")]
    FutureDate,
    #[error("'{0}' is not a currency this build prices in")]
    UnknownCurrency(String),
}

/// Check a holding before it is stored.
///
/// Refused rather than corrected. A holding is the user's claim about their
/// own money; silently adjusting one would replace what they said with a
/// guess, and they would have no way to notice.
pub fn validate(holding: &Holding, now: DateTime<Utc>) -> Result<(), HoldingError> {
    if holding.symbol.trim().is_empty() {
        return Err(HoldingError::MissingSymbol);
    }
    if !holding.quantity.is_finite() || holding.quantity <= 0.0 {
        return Err(HoldingError::NonPositiveQuantity);
    }
    if !holding.average_price.is_finite() || holding.average_price < 0.0 {
        return Err(HoldingError::NegativePrice);
    }
    // A little slack, so a client whose clock is a few seconds fast does not
    // get its own "today" rejected.
    if holding.acquired_at > now + chrono::Duration::days(1) {
        return Err(HoldingError::FutureDate);
    }
    if holding.currency.parse::<aureon_core::Currency>().is_err() {
        return Err(HoldingError::UnknownCurrency(holding.currency.clone()));
    }
    Ok(())
}

/// One holding valued at a current price.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValuedHolding {
    pub holding: Holding,
    /// `None` when no price could be fetched. Left absent rather than zeroed:
    /// a zero would read as "this is worthless" rather than "not priced".
    pub mark_price: Option<f64>,
    pub market_value: Option<f64>,
    pub cost_basis: f64,
    pub unrealized_pnl: Option<f64>,
    pub unrealized_pnl_pct: Option<f64>,
    /// Dividends received against this symbol, in the account's currency.
    pub dividends_received: f64,
}

/// The real book, valued.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RealPortfolio {
    pub base_currency: String,
    pub holdings: Vec<ValuedHolding>,
    pub total_cost: f64,
    /// Sum of the holdings that could be priced.
    pub total_value: f64,
    pub total_unrealized_pnl: f64,
    pub total_dividends: f64,
    /// Symbols that could not be priced, named rather than silently omitted
    /// from the totals.
    pub unpriced: Vec<String>,
}

/// Value a set of holdings.
///
/// `price_of` returns a mark already converted into the account's currency,
/// and `None` when it could not be obtained. `rate_of` converts a holding's
/// own cost currency into the account's.
pub fn value_holdings<P, R>(
    base_currency: &str,
    holdings: &[Holding],
    dividends: &[Dividend],
    mut price_of: P,
    mut rate_of: R,
) -> RealPortfolio
where
    P: FnMut(&Holding) -> Option<f64>,
    R: FnMut(&str) -> Option<f64>,
{
    let mut valued = Vec::with_capacity(holdings.len());
    let mut unpriced = Vec::new();
    let mut total_cost = 0.0;
    let mut total_value = 0.0;
    let mut total_unrealized = 0.0;

    for holding in holdings {
        // The cost was recorded in whatever currency the user paid in, so it
        // has to be converted before it can be compared with a mark.
        let cost_rate = rate_of(&holding.currency).unwrap_or(1.0);
        let cost_basis = holding.quantity * holding.average_price * cost_rate;

        let dividends_received: f64 = dividends
            .iter()
            .filter(|entry| entry.symbol.eq_ignore_ascii_case(&holding.symbol))
            .map(|entry| entry.net() * rate_of(&entry.currency).unwrap_or(1.0))
            .sum();

        let mark_price = price_of(holding);
        let market_value = mark_price.map(|price| price * holding.quantity);
        let unrealized = market_value.map(|value| value - cost_basis);

        if mark_price.is_none() {
            unpriced.push(holding.symbol.clone());
        } else {
            total_value += market_value.unwrap_or(0.0);
            total_unrealized += unrealized.unwrap_or(0.0);
        }

        total_cost += cost_basis;

        valued.push(ValuedHolding {
            unrealized_pnl_pct: unrealized.and_then(|pnl| {
                // Guarded: a holding recorded with a zero cost — a gift, or a
                // figure the user has not filled in — has no percentage, and
                // dividing would produce an infinity on screen.
                if cost_basis.abs() < f64::EPSILON {
                    None
                } else {
                    Some(pnl / cost_basis * 100.0)
                }
            }),
            holding: holding.clone(),
            mark_price,
            market_value,
            cost_basis,
            unrealized_pnl: unrealized,
            dividends_received,
        });
    }

    let total_dividends: f64 = dividends
        .iter()
        .map(|entry| entry.net() * rate_of(&entry.currency).unwrap_or(1.0))
        .sum();

    RealPortfolio {
        base_currency: base_currency.to_string(),
        holdings: valued,
        total_cost,
        total_value,
        total_unrealized_pnl: total_unrealized,
        total_dividends,
        unpriced,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(symbol: &str, quantity: f64, price: f64, currency: &str) -> Holding {
        Holding {
            id: format!("h-{symbol}"),
            symbol: symbol.to_string(),
            asset_class: "stock".to_string(),
            exchange: Some("TSE".to_string()),
            quantity,
            average_price: price,
            currency: currency.to_string(),
            acquired_at: Utc::now() - chrono::Duration::days(30),
            source: HoldingSource::Manual,
            note: String::new(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn a_holding_with_no_quantity_is_refused_with_a_useful_reason() {
        // Zero is not "sold" -- it is a row that means nothing, and the error
        // says what to do instead.
        let mut entry = holding("7203", 0.0, 3000.0, "JPY");
        let error = validate(&entry, Utc::now()).unwrap_err();
        assert!(error.to_string().contains("sale"), "{error}");

        entry.quantity = -5.0;
        assert!(validate(&entry, Utc::now()).is_err());
    }

    #[test]
    fn a_purchase_dated_in_the_future_is_refused() {
        let mut entry = holding("7203", 100.0, 3000.0, "JPY");
        entry.acquired_at = Utc::now() + chrono::Duration::days(30);
        assert_eq!(validate(&entry, Utc::now()), Err(HoldingError::FutureDate));
    }

    #[test]
    fn todays_date_is_accepted_even_if_the_clock_is_a_little_fast() {
        // A client a few seconds ahead must not have its own "today" refused.
        let mut entry = holding("7203", 100.0, 3000.0, "JPY");
        entry.acquired_at = Utc::now() + chrono::Duration::seconds(30);
        assert!(validate(&entry, Utc::now()).is_ok());
    }

    #[test]
    fn an_unknown_currency_is_refused_rather_than_assumed() {
        let mut entry = holding("7203", 100.0, 3000.0, "XYZ");
        assert!(matches!(
            validate(&entry, Utc::now()),
            Err(HoldingError::UnknownCurrency(_))
        ));

        entry.currency = "JPY".to_string();
        assert!(validate(&entry, Utc::now()).is_ok());
    }

    #[test]
    fn a_zero_cost_holding_is_allowed_but_has_no_percentage() {
        // A gift, or a figure not filled in yet. Dividing would put an
        // infinity on screen.
        let entry = holding("7203", 100.0, 0.0, "JPY");
        assert!(validate(&entry, Utc::now()).is_ok());

        let portfolio = value_holdings("JPY", &[entry], &[], |_| Some(3000.0), |_| Some(1.0));
        assert_eq!(portfolio.holdings[0].unrealized_pnl_pct, None);
        assert_eq!(portfolio.holdings[0].unrealized_pnl, Some(300_000.0));
    }

    #[test]
    fn a_cost_in_another_currency_is_converted_before_it_is_compared() {
        // 10 shares at $100 in a JPY book, at 150: ¥150,000 of cost. Marked
        // at ¥16,000 a share, the position is worth ¥160,000.
        let entry = holding("AAPL", 10.0, 100.0, "USD");
        let portfolio = value_holdings(
            "JPY",
            &[entry],
            &[],
            |_| Some(16_000.0),
            |currency| {
                if currency == "USD" {
                    Some(150.0)
                } else {
                    Some(1.0)
                }
            },
        );

        assert_eq!(portfolio.total_cost, 150_000.0);
        assert_eq!(portfolio.total_value, 160_000.0);
        assert_eq!(portfolio.total_unrealized_pnl, 10_000.0);
    }

    #[test]
    fn an_unpriced_holding_is_named_rather_than_counted_as_worthless() {
        // Counting it as zero would report a loss the user has not taken.
        let entry = holding("PRIVATE", 100.0, 500.0, "JPY");
        let portfolio = value_holdings("JPY", &[entry], &[], |_| None, |_| Some(1.0));

        assert_eq!(portfolio.unpriced, vec!["PRIVATE".to_string()]);
        assert_eq!(portfolio.total_value, 0.0);
        assert_eq!(portfolio.total_unrealized_pnl, 0.0);
        assert_eq!(portfolio.total_cost, 50_000.0);
        assert_eq!(portfolio.holdings[0].market_value, None);
    }

    #[test]
    fn a_dividend_reports_net_of_tax_withheld() {
        // The net is derived, never stored: a stored net and a stored gross
        // can disagree, and then neither can be trusted.
        let dividend = Dividend {
            id: "d1".to_string(),
            symbol: "7203".to_string(),
            amount: 10_000.0,
            tax_withheld: 2_031.0,
            currency: "JPY".to_string(),
            paid_at: Utc::now(),
            note: String::new(),
        };
        assert_eq!(dividend.net(), 7_969.0);
    }

    #[test]
    fn dividends_are_attributed_to_their_symbol_case_insensitively() {
        let entry = holding("aapl", 10.0, 100.0, "USD");
        let dividend = Dividend {
            id: "d1".to_string(),
            symbol: "AAPL".to_string(),
            amount: 100.0,
            tax_withheld: 10.0,
            currency: "USD".to_string(),
            paid_at: Utc::now(),
            note: String::new(),
        };

        let portfolio = value_holdings(
            "JPY",
            &[entry],
            &[dividend],
            |_| Some(16_000.0),
            |currency| {
                if currency == "USD" {
                    Some(150.0)
                } else {
                    Some(1.0)
                }
            },
        );

        // 90 USD net at 150 = ¥13,500.
        assert_eq!(portfolio.holdings[0].dividends_received, 13_500.0);
        assert_eq!(portfolio.total_dividends, 13_500.0);
    }

    #[test]
    fn a_source_round_trips_through_its_name() {
        for source in [
            HoldingSource::Manual,
            HoldingSource::Exchange,
            HoldingSource::Broker,
        ] {
            assert_eq!(source.as_str().parse::<HoldingSource>(), Ok(source));
        }
    }

    #[test]
    fn a_holding_without_a_source_is_treated_as_hand_entered() {
        // The cautious reading: an unlabelled figure is one nobody confirmed.
        let restored: Holding = serde_json::from_str(
            r#"{"id":"a","symbol":"7203","asset_class":"stock","quantity":100,
                "average_price":3000,"currency":"JPY",
                "acquired_at":"2026-01-01T00:00:00Z",
                "updated_at":"2026-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(restored.source, HoldingSource::Manual);
    }
}
