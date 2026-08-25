//! What is held now, what it cost, and what it is worth.
//!
//! The book side of this comes from the cost-basis engine; the market side
//! comes from a price lookup at one moment. Keeping them apart matters:
//! **book cost is a fact and market value is an estimate**, and a view that
//! blends them without saying which is which invites treating an unrealised
//! figure as money in hand.
//!
//! Nothing here is a taxable event. An unrealised gain is not income in Japan
//! or anywhere else this targets, so a position's appreciation appears in the
//! portfolio and never in [`crate::Calculation`].

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::cost_basis::Holding;
use crate::price::PriceSource;
use crate::transaction::Asset;

/// One asset's position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub asset: Asset,
    pub quantity: Decimal,
    /// Book cost of the whole position, in base fiat. A fact.
    pub cost: Decimal,
    /// Book cost per unit.
    pub unit_cost: Decimal,
    /// Price used for the valuation. `None` when none was available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Decimal>,
    /// Market value. `None` when the asset could not be priced — which is
    /// distinct from a value of zero, and shown differently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Decimal>,
    /// `value - cost`. Unrealised, and not taxable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unrealized: Option<Decimal>,
    /// Unrealised gain as a fraction of cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unrealized_pct: Option<Decimal>,
    /// Share of the portfolio's priced value, as a fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<Decimal>,
    /// Why this position could not be valued, when it could not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Position {
    /// True when the books say units are held that were never acquired.
    ///
    /// Always a data problem — a missing deposit, most often — never a real
    /// position. Surfaced rather than clamped, because clamping hides which
    /// asset needs fixing.
    pub fn is_impossible(&self) -> bool {
        self.quantity.is_sign_negative()
    }
}

/// Everything held, valued at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Portfolio {
    pub as_of: DateTime<Utc>,
    pub base_currency: Asset,
    /// Largest priced position first, then unpriced ones.
    pub positions: Vec<Position>,
    /// Book cost of everything held.
    pub total_cost: Decimal,
    /// Market value of the positions that could be priced.
    pub total_value: Decimal,
    /// `total_value - total_cost`, over the priced positions only.
    pub total_unrealized: Decimal,
    /// Assets that could not be priced, so a total is never quietly partial.
    pub unpriced: Vec<String>,
}

impl Portfolio {
    /// Unrealised gain as a fraction of what the priced positions cost.
    pub fn unrealized_pct(&self) -> Option<Decimal> {
        let priced_cost: Decimal = self
            .positions
            .iter()
            .filter(|position| position.value.is_some())
            .map(|position| position.cost)
            .sum();

        if priced_cost.is_zero() {
            return None;
        }
        Some(self.total_unrealized / priced_cost)
    }

    /// Whether every held asset could be valued.
    ///
    /// A client should say so when this is false: a total that silently omits
    /// an asset reads as a smaller portfolio rather than an incomplete one.
    pub fn is_complete(&self) -> bool {
        self.unpriced.is_empty()
    }

    /// Positions whose quantity is negative — always a data problem.
    pub fn impossible(&self) -> Vec<&Position> {
        self.positions
            .iter()
            .filter(|position| position.is_impossible())
            .collect()
    }
}

/// Value a set of holdings at a moment.
///
/// Holdings that round to nothing are dropped: an exchange leaves dust behind
/// after most trades, and a list padded with a hundred rows of 0.00000001 is
/// one nobody reads.
/// Value a book at its most recent known prices.
///
/// Distinct from [`value_at`] because the two ask different questions. A
/// historical valuation must refuse an observation from the wrong day; a
/// live one wants the newest close there is, even a stale one — reporting
/// that a holding has no value is a stronger and falser claim than reporting
/// it at yesterday's close.
pub fn value_now(
    holdings: &BTreeMap<String, Holding>,
    base: &Asset,
    prices: &dyn PriceSource,
) -> Portfolio {
    value_inner(holdings, base, prices, Utc::now(), true)
}

pub fn value_at(
    holdings: &BTreeMap<String, Holding>,
    base: &Asset,
    prices: &dyn PriceSource,
    as_of: DateTime<Utc>,
) -> Portfolio {
    value_inner(holdings, base, prices, as_of, false)
}

fn value_inner(
    holdings: &BTreeMap<String, Holding>,
    base: &Asset,
    prices: &dyn PriceSource,
    as_of: DateTime<Utc>,
    latest: bool,
) -> Portfolio {
    /// Below this, a holding is exchange dust rather than a position.
    const DUST: &str = "0.00000001";
    let dust: Decimal = DUST.parse().expect("a literal decimal parses");

    let mut positions = Vec::new();
    let mut unpriced = Vec::new();
    let mut total_cost = Decimal::ZERO;
    let mut total_value = Decimal::ZERO;

    for holding in holdings.values() {
        // Negative quantities are kept: they mean the history has a hole, and
        // the user needs to see which asset.
        if holding.quantity.abs() < dust && !holding.quantity.is_sign_negative() {
            continue;
        }

        let unit_cost = holding.average_cost();
        total_cost += holding.cost;

        let priced = if latest {
            prices.latest_price(&holding.asset, base).ok()
        } else {
            prices.price_at(&holding.asset, base, as_of).ok()
        };
        let value = priced.map(|price| price * holding.quantity);

        if let Some(value) = value {
            total_value += value;
        } else {
            unpriced.push(holding.asset.as_str().to_string());
        }

        let unrealized = value.map(|value| value - holding.cost);
        let unrealized_pct = match (unrealized, holding.cost.is_zero()) {
            (Some(gain), false) => Some(gain / holding.cost),
            _ => None,
        };

        positions.push(Position {
            asset: holding.asset.clone(),
            quantity: holding.quantity,
            cost: holding.cost,
            unit_cost,
            price: priced,
            value,
            unrealized,
            unrealized_pct,
            // Filled once the total is known.
            weight: None,
            note: if priced.is_none() {
                Some(format!(
                    "no price for {} — supply one to include it in the total",
                    holding.asset
                ))
            } else if holding.quantity.is_sign_negative() {
                Some(format!(
                    "more {} was disposed of than acquired — a deposit is probably missing",
                    holding.asset
                ))
            } else {
                None
            },
        });
    }

    if !total_value.is_zero() {
        for position in &mut positions {
            position.weight = position.value.map(|value| value / total_value);
        }
    }

    // Largest first, with the unpriced ones after: a user scanning a portfolio
    // is looking for what dominates it.
    positions.sort_by(|left, right| {
        right
            .value
            .unwrap_or(Decimal::MIN)
            .cmp(&left.value.unwrap_or(Decimal::MIN))
    });

    Portfolio {
        as_of,
        base_currency: base.clone(),
        positions,
        total_cost,
        total_value,
        total_unrealized: total_value
            - holdings
                .values()
                .filter(|holding| prices.price_at(&holding.asset, base, as_of).is_ok())
                .map(|holding| holding.cost)
                .sum::<Decimal>(),
        unpriced,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::price::PriceTable;
    use rust_decimal_macros::dec;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn holdings(entries: &[(&str, Decimal, Decimal)]) -> BTreeMap<String, Holding> {
        entries
            .iter()
            .map(|(ticker, quantity, cost)| {
                (
                    ticker.to_string(),
                    Holding {
                        asset: Asset::new(ticker),
                        quantity: *quantity,
                        cost: *cost,
                    },
                )
            })
            .collect()
    }

    fn prices() -> PriceTable {
        let mut table = PriceTable::new("test");
        let jpy = Asset::new("JPY");
        table.insert(
            &Asset::new("BTC"),
            &jpy,
            at("2026-12-31T00:00:00Z"),
            dec!(12000000),
        );
        table.insert(
            &Asset::new("ETH"),
            &jpy,
            at("2026-12-31T00:00:00Z"),
            dec!(600000),
        );
        table
    }

    #[test]
    fn a_position_reports_its_cost_and_its_value_separately() {
        // Book cost is a fact; market value is an estimate. Blending them
        // invites treating an unrealised figure as money in hand.
        let portfolio = value_at(
            &holdings(&[("BTC", dec!(1), dec!(9000000))]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );

        let position = &portfolio.positions[0];
        assert_eq!(position.cost, dec!(9000000));
        assert_eq!(position.value, Some(dec!(12000000)));
        assert_eq!(position.unrealized, Some(dec!(3000000)));
        assert_eq!(position.unit_cost, dec!(9000000));
    }

    #[test]
    fn unrealised_gain_is_reported_as_a_fraction_of_cost() {
        let portfolio = value_at(
            &holdings(&[("BTC", dec!(1), dec!(9000000))]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );
        // 3,000,000 on 9,000,000.
        assert_eq!(
            portfolio.positions[0].unrealized_pct,
            Some(dec!(3000000) / dec!(9000000))
        );
    }

    #[test]
    fn weights_are_a_share_of_the_priced_total() {
        let portfolio = value_at(
            &holdings(&[
                ("BTC", dec!(1), dec!(9000000)),  // 12,000,000
                ("ETH", dec!(10), dec!(4000000)), //  6,000,000
            ]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );

        assert_eq!(portfolio.total_value, dec!(18000000));
        let btc = &portfolio.positions[0];
        assert_eq!(btc.asset, Asset::new("BTC"));
        assert_eq!(btc.weight, Some(dec!(12000000) / dec!(18000000)));
    }

    #[test]
    fn the_largest_position_comes_first() {
        let portfolio = value_at(
            &holdings(&[
                ("ETH", dec!(10), dec!(4000000)),
                ("BTC", dec!(1), dec!(9000000)),
            ]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );
        assert_eq!(portfolio.positions[0].asset, Asset::new("BTC"));
    }

    #[test]
    fn an_asset_with_no_price_is_named_rather_than_valued_at_zero() {
        // Zero would quietly shrink the portfolio; naming it says the total is
        // incomplete and which asset to supply a price for.
        let portfolio = value_at(
            &holdings(&[
                ("BTC", dec!(1), dec!(9000000)),
                ("MYTOKEN", dec!(1000), dec!(50000)),
            ]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );

        assert!(!portfolio.is_complete());
        assert_eq!(portfolio.unpriced, vec!["MYTOKEN"]);

        let token = portfolio
            .positions
            .iter()
            .find(|position| position.asset == Asset::new("MYTOKEN"))
            .unwrap();
        assert_eq!(token.value, None);
        assert!(token.note.as_ref().unwrap().contains("no price"));
    }

    #[test]
    fn an_unpriced_position_does_not_distort_the_unrealised_total() {
        // Its cost must be excluded too, or the portfolio would show a loss
        // equal to whatever the unpriced asset cost.
        let portfolio = value_at(
            &holdings(&[
                ("BTC", dec!(1), dec!(9000000)),
                ("MYTOKEN", dec!(1000), dec!(50000)),
            ]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );

        assert_eq!(portfolio.total_unrealized, dec!(3000000));
        // The full book cost still includes it, and says so separately.
        assert_eq!(portfolio.total_cost, dec!(9050000));
    }

    #[test]
    fn an_unpriced_position_sorts_after_the_priced_ones() {
        let portfolio = value_at(
            &holdings(&[
                ("MYTOKEN", dec!(1000), dec!(50000)),
                ("ETH", dec!(1), dec!(400000)),
            ]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );
        assert_eq!(portfolio.positions[0].asset, Asset::new("ETH"));
    }

    #[test]
    fn exchange_dust_is_dropped_rather_than_listed() {
        // A list padded with a hundred rows of 0.00000001 is one nobody reads.
        let portfolio = value_at(
            &holdings(&[
                ("BTC", dec!(1), dec!(9000000)),
                ("ETH", dec!(0.000000001), dec!(0)),
            ]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );
        assert_eq!(portfolio.positions.len(), 1);
    }

    #[test]
    fn a_negative_quantity_is_surfaced_rather_than_hidden() {
        // It always means the history has a hole. Clamping it would hide which
        // asset needs a missing deposit.
        let portfolio = value_at(
            &holdings(&[("BTC", dec!(-0.5), dec!(-4500000))]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );

        assert_eq!(portfolio.impossible().len(), 1);
        assert!(portfolio.positions[0]
            .note
            .as_ref()
            .unwrap()
            .contains("deposit"));
    }

    #[test]
    fn an_empty_portfolio_totals_zero_rather_than_failing() {
        let portfolio = value_at(
            &BTreeMap::new(),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );
        assert!(portfolio.positions.is_empty());
        assert_eq!(portfolio.total_value, Decimal::ZERO);
        assert_eq!(portfolio.unrealized_pct(), None);
        assert!(portfolio.is_complete());
    }

    #[test]
    fn a_position_acquired_for_nothing_has_no_percentage() {
        // An airdrop valued at zero would otherwise divide by zero.
        let portfolio = value_at(
            &holdings(&[("ETH", dec!(1), dec!(0))]),
            &Asset::new("JPY"),
            &prices(),
            at("2026-12-31T00:00:00Z"),
        );
        assert_eq!(portfolio.positions[0].unrealized_pct, None);
        assert_eq!(portfolio.positions[0].unrealized, Some(dec!(600000)));
    }
}

#[cfg(test)]
mod latest_price_tests {
    use super::*;
    use crate::price::{PriceTable, Resolution};
    use chrono::TimeZone;

    fn book(asset: &str, quantity: &str, cost: &str) -> BTreeMap<String, Holding> {
        let mut holdings = BTreeMap::new();
        holdings.insert(
            asset.to_string(),
            Holding {
                asset: Asset::new(asset),
                quantity: quantity.parse().unwrap(),
                cost: cost.parse().unwrap(),
            },
        );
        holdings
    }

    /// A daily table whose newest close is this morning's.
    fn daily_table() -> PriceTable {
        let mut table = PriceTable::new("test").with_resolution(Resolution::Daily);
        let midnight = Utc::now().date_naive().and_hms_opt(0, 0, 0).unwrap();
        table.insert(
            &Asset::new("BTC"),
            &Asset::new("JPY"),
            Utc.from_utc_datetime(&midnight),
            "12000000".parse().unwrap(),
        );
        table
    }

    #[test]
    fn a_live_valuation_uses_this_mornings_close_all_day() {
        // The bug this exists for: with a 13-hour tolerance, every crypto
        // holding read as unpriced from 13:00 UTC until the next bar landed,
        // so the portfolio reported zero value for most of the day.
        let table = daily_table();
        let holdings = book("BTC", "0.5", "4000000");

        let portfolio = value_now(&holdings, &Asset::new("JPY"), &table);

        assert!(
            portfolio.unpriced.is_empty(),
            "reported unpriced: {:?}",
            portfolio.unpriced
        );
        assert_eq!(portfolio.total_value, "6000000".parse::<Decimal>().unwrap());
    }

    #[test]
    fn a_historical_valuation_still_refuses_a_price_from_the_wrong_day() {
        // The other half of the split: reaching across days would answer
        // "what was this worth then" with a number from a different day.
        let table = daily_table();
        let holdings = book("BTC", "0.5", "4000000");
        let long_ago = Utc::now() - chrono::Duration::days(30);

        let portfolio = value_at(&holdings, &Asset::new("JPY"), &table, long_ago);

        assert_eq!(portfolio.unpriced, vec!["BTC".to_string()]);
        assert_eq!(portfolio.total_value, Decimal::ZERO);
    }

    #[test]
    fn an_asset_with_no_observation_at_all_is_still_unpriced() {
        // "Newest available" must not become "any number at all".
        let table = daily_table();
        let holdings = book("DOGE", "100", "5000");

        let portfolio = value_now(&holdings, &Asset::new("JPY"), &table);
        assert_eq!(portfolio.unpriced, vec!["DOGE".to_string()]);
    }
}
