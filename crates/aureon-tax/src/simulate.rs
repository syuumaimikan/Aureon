//! What a trade would do to this year's figures, before making it.
//!
//! The question people actually have in December is "if I sell this, what does
//! it add to what I owe?" — and it is answerable exactly, because the cost
//! basis is already known. This runs the real engine over the real history
//! plus a hypothetical trade, so the answer comes from the same code that
//! produces the filed number rather than a simplified copy of it.
//!
//! # Nothing is placed
//!
//! A simulation never writes a transaction. That is worth stating in the type:
//! [`Simulation`] holds only figures, and there is no path from here to the
//! trading engine.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::cost_basis::{to_filing_precision, Engine, Holding, Method};
use crate::error::TaxResult;
use crate::price::PriceSource;
use crate::transaction::{Asset, Transaction, TxKind, Venue};

/// A trade to consider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposedTrade {
    pub kind: TxKind,
    pub asset: Asset,
    /// How much of it. `None` means everything held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<Decimal>,
    /// A fiat amount to raise instead of a quantity — "sell ¥1,000,000 of BTC".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proceeds: Option<Decimal>,
    /// When. Defaults to now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<DateTime<Utc>>,
}

impl ProposedTrade {
    /// Sell a quantity.
    pub fn sell(asset: impl Into<Asset>, quantity: Decimal) -> Self {
        Self {
            kind: TxKind::Sell,
            asset: asset.into(),
            quantity: Some(quantity),
            proceeds: None,
            at: None,
        }
    }

    /// Sell enough to raise an amount.
    pub fn sell_for(asset: impl Into<Asset>, proceeds: Decimal) -> Self {
        Self {
            kind: TxKind::Sell,
            asset: asset.into(),
            quantity: None,
            proceeds: Some(proceeds),
            at: None,
        }
    }

    /// Sell the whole position.
    pub fn sell_all(asset: impl Into<Asset>) -> Self {
        Self {
            kind: TxKind::Sell,
            asset: asset.into(),
            quantity: None,
            proceeds: None,
            at: None,
        }
    }
}

/// What the trade would do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Simulation {
    pub asset: Asset,
    /// Units that would be disposed of.
    pub quantity: Decimal,
    /// Price used. An estimate — the fill will differ.
    pub price: Decimal,
    /// What would be received, in base fiat.
    pub proceeds: Decimal,
    /// Book cost of those units under the account's method.
    pub cost: Decimal,
    /// The gain this one trade would realise.
    pub gain: Decimal,

    /// Realised gain for the year as it stands.
    pub year_gain_before: Decimal,
    /// Realised gain for the year with this trade included.
    pub year_gain_after: Decimal,
    /// The difference. Under 移動平均法 this equals `gain`; under 総平均法 it
    /// need not, because adding a disposal does not change the pooled average
    /// but adding an *acquisition* would.
    pub year_gain_delta: Decimal,

    /// Taxable total for the year, before and after.
    pub taxable_before: Decimal,
    pub taxable_after: Decimal,

    /// What would remain of this asset.
    pub remaining_quantity: Decimal,
    pub remaining_cost: Decimal,

    pub method: Method,
    /// Things that make this estimate less exact than it looks.
    pub caveats: Vec<String>,
}

impl Simulation {
    /// True when the trade would realise a loss.
    pub fn is_loss(&self) -> bool {
        self.gain.is_sign_negative()
    }
}

/// Work out what a proposed trade would do to the year.
///
/// `history` is everything up to now, `opening` the position carried into the
/// year. The engine runs twice — once as things stand, once with the trade
/// appended — so the difference is produced by the same code that produces the
/// filed figure.
#[allow(clippy::too_many_arguments)]
pub fn simulate(
    proposal: &ProposedTrade,
    history: &[Transaction],
    opening: &BTreeMap<String, Holding>,
    method: Method,
    base: &Asset,
    prices: &dyn PriceSource,
) -> TaxResult<Simulation> {
    let at = proposal.at.unwrap_or_else(Utc::now);
    let engine = Engine::new(method, base.clone(), prices);

    let before = engine.run(history, opening)?;
    let held = before
        .holdings
        .get(proposal.asset.as_str())
        .cloned()
        .unwrap_or_else(|| Holding::new(proposal.asset.clone()));

    let price = prices.price_at(&proposal.asset, base, at)?;

    // Resolve however the trade was expressed into a quantity.
    let quantity = match (proposal.quantity, proposal.proceeds) {
        (Some(quantity), _) => quantity,
        (None, Some(target)) if !price.is_zero() => target / price,
        // Neither given: the whole position.
        _ => held.quantity,
    };

    let mut caveats = Vec::new();

    if quantity > held.quantity {
        caveats.push(format!(
            "This would dispose of {} {} but only {} is held, so part of it has no cost \
             basis and the gain shown is the most it could be.",
            quantity, proposal.asset, held.quantity
        ));
    }

    caveats.push(
        "The price is the last one available, not a quote. An actual fill differs, and \
         so will the realised gain."
            .to_string(),
    );

    if method == Method::TotalAverage {
        caveats.push(
            "Under 総平均法 the average cost pools the whole year. Any further \
             acquisition before 31 December changes this figure."
                .to_string(),
        );
    }

    let proceeds = price * quantity;

    // The proposed trade, run through the real engine rather than approximated.
    let hypothetical = Transaction::new(
        at,
        proposal.kind,
        proposal.asset.as_str(),
        quantity,
        Venue::manual(),
    )
    .with_quote(base.as_str(), proceeds)
    .with_comment("simulated — not placed");

    let mut extended = history.to_vec();
    extended.push(hypothetical.clone());
    let after = engine.run(&extended, opening)?;

    // The gain attributable to this trade, as the engine computed it.
    let entry = after
        .realized
        .iter()
        .find(|entry| entry.transaction_id == hypothetical.id);

    let (cost, gain) = match entry {
        Some(entry) => (entry.cost, entry.gain),
        // Only reachable if the trade realised nothing — a disposal of fiat,
        // or of nothing at all.
        None => (Decimal::ZERO, Decimal::ZERO),
    };

    let remaining = after
        .holdings
        .get(proposal.asset.as_str())
        .cloned()
        .unwrap_or_else(|| Holding::new(proposal.asset.clone()));

    Ok(Simulation {
        asset: proposal.asset.clone(),
        quantity,
        price,
        proceeds: to_filing_precision(proceeds),
        cost: to_filing_precision(cost),
        gain: to_filing_precision(gain),

        year_gain_before: to_filing_precision(before.total_gain()),
        year_gain_after: to_filing_precision(after.total_gain()),
        year_gain_delta: to_filing_precision(after.total_gain() - before.total_gain()),

        taxable_before: to_filing_precision(before.taxable_total()),
        taxable_after: to_filing_precision(after.taxable_total()),

        remaining_quantity: remaining.quantity,
        remaining_cost: to_filing_precision(remaining.cost),

        method,
        caveats,
    })
}

/// How much of an asset could be sold without the year's gain exceeding a cap.
///
/// The December question in its other form: "how much can I realise and stay
/// under a threshold?" Solved by bisection over [`simulate`] rather than
/// algebraically, because the answer depends on the method — under 総平均法 the
/// unit cost is a pooled figure that a partial sale does not move, and under
/// 移動平均法 it does not move either, but the reasoning differs and only one
/// of them stays linear if income or other disposals are involved.
///
/// Returns `None` when the cap is already exceeded before any sale.
#[allow(clippy::too_many_arguments)]
pub fn quantity_within_gain_cap(
    asset: &Asset,
    cap: Decimal,
    history: &[Transaction],
    opening: &BTreeMap<String, Holding>,
    method: Method,
    base: &Asset,
    prices: &dyn PriceSource,
    at: Option<DateTime<Utc>>,
) -> TaxResult<Option<Decimal>> {
    let engine = Engine::new(method, base.clone(), prices);
    let before = engine.run(history, opening)?;
    if before.taxable_total() > cap {
        return Ok(None);
    }

    let held = before
        .holdings
        .get(asset.as_str())
        .map(|holding| holding.quantity)
        .unwrap_or(Decimal::ZERO);

    if held <= Decimal::ZERO {
        return Ok(Some(Decimal::ZERO));
    }

    // Selling everything might still be under the cap.
    let whole = simulate(
        &ProposedTrade {
            kind: TxKind::Sell,
            asset: asset.clone(),
            quantity: Some(held),
            proceeds: None,
            at,
        },
        history,
        opening,
        method,
        base,
        prices,
    )?;
    if whole.taxable_after <= cap {
        return Ok(Some(held));
    }

    // Bisect. Thirty iterations resolves a whole coin to below a satoshi,
    // which is far finer than any exchange will fill.
    let mut low = Decimal::ZERO;
    let mut high = held;
    for _ in 0..30 {
        let mid = (low + high) / Decimal::TWO;
        let outcome = simulate(
            &ProposedTrade {
                kind: TxKind::Sell,
                asset: asset.clone(),
                quantity: Some(mid),
                proceeds: None,
                at,
            },
            history,
            opening,
            method,
            base,
            prices,
        )?;

        if outcome.taxable_after <= cap {
            low = mid;
        } else {
            high = mid;
        }
    }

    // The lower bound, so the answer never exceeds the cap.
    Ok(Some(low))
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

    fn jpy() -> Asset {
        Asset::new("JPY")
    }

    fn prices() -> PriceTable {
        let mut table = PriceTable::new("test");
        let btc = Asset::new("BTC");
        table.insert(&btc, &jpy(), at("2026-03-01T00:00:00Z"), dec!(9000000));
        table.insert(&btc, &jpy(), at("2026-12-01T00:00:00Z"), dec!(12000000));
        table
    }

    fn bought_one_btc() -> Vec<Transaction> {
        vec![Transaction::new(
            at("2026-03-01T00:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(1),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(9000000))]
    }

    #[test]
    fn selling_part_of_a_position_reports_the_gain_it_would_realise() {
        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell("BTC", dec!(0.5))
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        // Half a coin: 6,000,000 received against 4,500,000 of cost.
        assert_eq!(outcome.proceeds, dec!(6000000));
        assert_eq!(outcome.cost, dec!(4500000));
        assert_eq!(outcome.gain, dec!(1500000));
        assert_eq!(outcome.remaining_quantity, dec!(0.5));
    }

    #[test]
    fn the_year_total_moves_by_exactly_the_trades_gain() {
        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell("BTC", dec!(0.5))
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        assert_eq!(outcome.year_gain_before, Decimal::ZERO);
        assert_eq!(outcome.year_gain_after, dec!(1500000));
        assert_eq!(outcome.year_gain_delta, outcome.gain);
    }

    #[test]
    fn a_fiat_amount_is_converted_into_a_quantity() {
        // "Sell ¥1,000,000 of BTC" is how people actually think about it.
        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell_for("BTC", dec!(1200000))
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        // At 12,000,000 a coin, 1,200,000 buys a tenth.
        assert_eq!(outcome.quantity, dec!(0.1));
        assert_eq!(outcome.proceeds, dec!(1200000));
    }

    #[test]
    fn selling_everything_leaves_nothing_behind() {
        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell_all("BTC")
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        assert_eq!(outcome.quantity, dec!(1));
        assert_eq!(outcome.gain, dec!(3000000));
        assert_eq!(outcome.remaining_quantity, Decimal::ZERO);
        assert_eq!(outcome.remaining_cost, Decimal::ZERO);
    }

    #[test]
    fn a_simulation_always_says_the_price_is_not_a_quote() {
        // The figure looks exact and is not; the fill will differ.
        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell("BTC", dec!(0.5))
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        assert!(outcome
            .caveats
            .iter()
            .any(|caveat| caveat.contains("not a quote")));
    }

    #[test]
    fn total_average_warns_that_a_later_purchase_moves_the_figure() {
        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell("BTC", dec!(0.5))
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::TotalAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        assert!(outcome
            .caveats
            .iter()
            .any(|caveat| caveat.contains("総平均法")));
    }

    #[test]
    fn selling_more_than_is_held_says_so_rather_than_producing_a_tidy_number() {
        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell("BTC", dec!(5))
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        assert!(outcome
            .caveats
            .iter()
            .any(|caveat| caveat.contains("only 1 is held")));
    }

    #[test]
    fn a_loss_is_reported_as_one() {
        let mut table = PriceTable::new("test");
        table.insert(
            &Asset::new("BTC"),
            &jpy(),
            at("2026-03-01T00:00:00Z"),
            dec!(9000000),
        );
        table.insert(
            &Asset::new("BTC"),
            &jpy(),
            at("2026-12-01T00:00:00Z"),
            dec!(6000000),
        );

        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell_all("BTC")
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &table,
        )
        .unwrap();

        assert!(outcome.is_loss());
        assert_eq!(outcome.gain, dec!(-3000000));
    }

    #[test]
    fn the_simulated_trade_is_marked_as_not_placed() {
        // It exists only inside the calculation; nothing here writes a
        // transaction or reaches the trading engine.
        let history = bought_one_btc();
        let before = history.len();

        let _ = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell("BTC", dec!(0.5))
            },
            &history,
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        assert_eq!(history.len(), before, "the history must not be touched");
    }

    #[test]
    fn how_much_can_be_sold_under_a_cap_is_answerable() {
        // The December question: realise up to 200,000 of gain and no more.
        let answer = quantity_within_gain_cap(
            &Asset::new("BTC"),
            dec!(200000),
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
            Some(at("2026-12-01T00:00:00Z")),
        )
        .unwrap()
        .expect("the cap is not yet exceeded");

        // A coin costing 9,000,000 now worth 12,000,000 gains 3,000,000 in
        // full, so 200,000 of gain is a fifteenth of the position.
        let expected = dec!(200000) / dec!(3000000);
        assert!(
            (answer - expected).abs() < dec!(0.000001),
            "expected about {expected}, got {answer}"
        );
    }

    #[test]
    fn the_answer_never_exceeds_the_cap() {
        // Bisection converges from below on purpose: an answer that overshoots
        // would be worse than useless.
        let answer = quantity_within_gain_cap(
            &Asset::new("BTC"),
            dec!(200000),
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
            Some(at("2026-12-01T00:00:00Z")),
        )
        .unwrap()
        .unwrap();

        let outcome = simulate(
            &ProposedTrade {
                at: Some(at("2026-12-01T00:00:00Z")),
                ..ProposedTrade::sell("BTC", answer)
            },
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
        )
        .unwrap();

        assert!(outcome.taxable_after <= dec!(200000));
    }

    #[test]
    fn selling_the_whole_position_is_the_answer_when_it_fits_under_the_cap() {
        let answer = quantity_within_gain_cap(
            &Asset::new("BTC"),
            dec!(10000000),
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
            Some(at("2026-12-01T00:00:00Z")),
        )
        .unwrap();

        assert_eq!(answer, Some(dec!(1)));
    }

    #[test]
    fn a_cap_already_exceeded_reports_that_rather_than_zero() {
        // Zero would read as "sell nothing and you are fine", which is the
        // opposite of true.
        let history = vec![
            bought_one_btc().remove(0),
            Transaction::new(
                at("2026-12-01T00:00:00Z"),
                TxKind::Sell,
                "BTC",
                dec!(1),
                Venue::exchange("bitflyer"),
            )
            .with_quote("JPY", dec!(12000000)),
        ];

        let answer = quantity_within_gain_cap(
            &Asset::new("BTC"),
            dec!(200000),
            &history,
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
            Some(at("2026-12-01T00:00:00Z")),
        )
        .unwrap();

        assert_eq!(answer, None);
    }

    #[test]
    fn nothing_held_means_nothing_can_be_sold() {
        let answer = quantity_within_gain_cap(
            &Asset::new("ETH"),
            dec!(200000),
            &bought_one_btc(),
            &BTreeMap::new(),
            Method::MovingAverage,
            &jpy(),
            &prices(),
            Some(at("2026-12-01T00:00:00Z")),
        )
        .unwrap();

        assert_eq!(answer, Some(Decimal::ZERO));
    }
}
