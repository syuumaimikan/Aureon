//! The whole history, computed year by year.
//!
//! Years cannot be computed independently: each one's closing position is the
//! next one's opening cost, and a year run in isolation reports a gain
//! overstated by everything unrealised at its start. So this walks them in
//! order and carries the position forward, which is also the only way to
//! produce a correct figure for a single recent year from a full history.
//!
//! This is the entry point most callers want — the API, the CLI, and the UI
//! all go through [`Ledger`] rather than assembling an [`Engine`] themselves.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::cost_basis::{Calculation, Engine, Holding, Method};
use crate::error::TaxResult;
use crate::portfolio::{value_at, value_now, Portfolio};
use crate::price::PriceSource;
use crate::report::{annual, AnnualReport, TaxYear};
use crate::simulate::{simulate, ProposedTrade, Simulation};
use crate::transaction::{Asset, Transaction};

/// How an account's books are kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerSettings {
    pub method: Method,
    /// What the books are denominated in.
    pub base_currency: String,
    /// The zone tax years are measured in.
    pub timezone: String,
}

impl Default for LedgerSettings {
    fn default() -> Self {
        Self {
            // The NTA's default when no election has been filed.
            method: Method::TotalAverage,
            base_currency: "JPY".to_string(),
            timezone: "Asia/Tokyo".to_string(),
        }
    }
}

impl LedgerSettings {
    pub fn base(&self) -> Asset {
        Asset::new(&self.base_currency)
    }
}

/// One year's figures plus the position it hands on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YearResult {
    pub report: AnnualReport,
    /// The position at year end, which opens the next year.
    pub closing: BTreeMap<String, Holding>,
}

/// Every year in a history, computed in sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerResult {
    pub settings: LedgerSettings,
    /// Oldest year first.
    pub years: Vec<YearResult>,
    /// Position after the last year — what is held now.
    pub holdings: BTreeMap<String, Holding>,
}

impl LedgerResult {
    /// One year's report.
    pub fn year(&self, year: i32) -> Option<&AnnualReport> {
        self.years
            .iter()
            .map(|entry| &entry.report)
            .find(|report| report.year == year)
    }

    /// The most recent year computed.
    pub fn latest(&self) -> Option<&AnnualReport> {
        self.years.last().map(|entry| &entry.report)
    }

    /// Every year that could not be fully computed.
    ///
    /// A client should block filing on this rather than presenting a total
    /// that quietly excluded something.
    pub fn incomplete_years(&self) -> Vec<i32> {
        self.years
            .iter()
            .filter(|entry| !entry.report.is_filable())
            .map(|entry| entry.report.year)
            .collect()
    }
}

/// An account's transaction history, and everything derivable from it.
pub struct Ledger {
    settings: LedgerSettings,
    transactions: Vec<Transaction>,
}

impl Ledger {
    /// Build from a history. The order it arrives in does not matter.
    pub fn new(settings: LedgerSettings, mut transactions: Vec<Transaction>) -> Self {
        transactions.sort_by(|left, right| {
            left.timestamp
                .cmp(&right.timestamp)
                .then_with(|| left.id.cmp(&right.id))
        });
        Self {
            settings,
            transactions,
        }
    }

    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }

    pub fn settings(&self) -> &LedgerSettings {
        &self.settings
    }

    /// Compute every year, carrying each closing position into the next.
    pub fn run(&self, prices: &dyn PriceSource) -> TaxResult<LedgerResult> {
        let base = self.settings.base();
        let engine = Engine::new(self.settings.method, base.clone(), prices);

        let years = crate::report::years_covered(&self.transactions, &self.settings.timezone);
        let mut carried: BTreeMap<String, Holding> = BTreeMap::new();
        let mut results = Vec::new();

        for year in years {
            let (_, during) = year.partition(&self.transactions);
            let owned: Vec<Transaction> = during.into_iter().cloned().collect();

            let calculation = engine.run(&owned, &carried)?;
            let report = annual(&year, &calculation, &carried, owned.len());

            carried = calculation.holdings.clone();
            results.push(YearResult {
                report,
                closing: carried.clone(),
            });
        }

        Ok(LedgerResult {
            settings: self.settings.clone(),
            years: results,
            holdings: carried,
        })
    }

    /// Holdings as they stand after the whole history.
    pub fn holdings(&self, prices: &dyn PriceSource) -> TaxResult<BTreeMap<String, Holding>> {
        let base = self.settings.base();
        let engine = Engine::new(self.settings.method, base, prices);
        Ok(engine.run(&self.transactions, &BTreeMap::new())?.holdings)
    }

    /// The current portfolio, valued at a moment.
    pub fn portfolio(
        &self,
        prices: &dyn PriceSource,
        as_of: DateTime<Utc>,
    ) -> TaxResult<Portfolio> {
        let holdings = self.holdings(prices)?;
        Ok(value_at(&holdings, &self.settings.base(), prices, as_of))
    }

    /// The book at its most recent known prices.
    ///
    /// What a "what am I holding" screen wants. `portfolio` answers the
    /// historical question and refuses a price from the wrong day, which is
    /// right for a valuation as of a past moment and wrong for a live one:
    /// with daily bars it would report every holding as unpriced from 13:00
    /// UTC onwards.
    pub fn portfolio_now(&self, prices: &dyn PriceSource) -> TaxResult<Portfolio> {
        let holdings = self.holdings(prices)?;
        Ok(value_now(&holdings, &self.settings.base(), prices))
    }

    /// One year's figures, computed with everything before it carried in.
    ///
    /// The important part is `opening`: asking for 2026 alone from a history
    /// that starts in 2021 must still price 2026's disposals against what they
    /// actually cost.
    pub fn report_for(&self, year: i32, prices: &dyn PriceSource) -> TaxResult<AnnualReport> {
        let full = self.run(prices)?;
        full.year(year).cloned().ok_or_else(|| {
            crate::error::TaxError::Incomplete(format!("there are no transactions in {year}"))
        })
    }

    /// The raw calculation for one year, for callers that want the rows.
    pub fn calculation_for(&self, year: i32, prices: &dyn PriceSource) -> TaxResult<Calculation> {
        let base = self.settings.base();
        let engine = Engine::new(self.settings.method, base, prices);

        let target = TaxYear {
            year,
            timezone: self.settings.timezone.clone(),
        };

        // Everything before the year, to build the opening position.
        let (before, during) = target.partition(&self.transactions);
        let earlier: Vec<Transaction> = before.into_iter().cloned().collect();
        let opening = engine.run(&earlier, &BTreeMap::new())?.holdings;

        let owned: Vec<Transaction> = during.into_iter().cloned().collect();
        engine.run(&owned, &opening)
    }

    /// What a proposed trade would do to the current year.
    pub fn simulate(
        &self,
        proposal: &ProposedTrade,
        prices: &dyn PriceSource,
    ) -> TaxResult<Simulation> {
        let at = proposal.at.unwrap_or_else(Utc::now);
        let zone: chrono_tz::Tz = self.settings.timezone.parse().unwrap_or(chrono_tz::UTC);
        let year = TaxYear {
            // The year the trade would fall in, in the ledger's own calendar.
            year: chrono::Datelike::year(&at.with_timezone(&zone)),
            timezone: self.settings.timezone.clone(),
        };

        // Only this year's transactions, with the earlier ones as an opening
        // position: a simulation reports the effect on *this year's* figures,
        // and including prior years would inflate the before-and-after.
        let (before, during) = year.partition(&self.transactions);
        let base = self.settings.base();
        let engine = Engine::new(self.settings.method, base.clone(), prices);

        let earlier: Vec<Transaction> = before.into_iter().cloned().collect();
        let opening = engine.run(&earlier, &BTreeMap::new())?.holdings;
        let owned: Vec<Transaction> = during.into_iter().cloned().collect();

        simulate(
            proposal,
            &owned,
            &opening,
            self.settings.method,
            &base,
            prices,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::price::PriceTable;
    use crate::transaction::{TxKind, Venue};
    use rust_decimal::Decimal;
    use rust_decimal_macros::dec;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn prices() -> PriceTable {
        let mut table = PriceTable::new("test");
        let btc = Asset::new("BTC");
        let jpy = Asset::new("JPY");
        table.insert(&btc, &jpy, at("2025-06-01T00:00:00Z"), dec!(5000000));
        table.insert(&btc, &jpy, at("2026-06-01T00:00:00Z"), dec!(11000000));
        table.insert(&btc, &jpy, at("2026-12-01T00:00:00Z"), dec!(12000000));
        table
    }

    fn buy(when: &str, amount: Decimal, cost: Decimal) -> Transaction {
        Transaction::new(
            at(when),
            TxKind::Buy,
            "BTC",
            amount,
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", cost)
    }

    fn sell(when: &str, amount: Decimal, proceeds: Decimal) -> Transaction {
        Transaction::new(
            at(when),
            TxKind::Sell,
            "BTC",
            amount,
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", proceeds)
    }

    fn two_years() -> Ledger {
        Ledger::new(
            LedgerSettings {
                method: Method::MovingAverage,
                ..LedgerSettings::default()
            },
            vec![
                buy("2025-06-01T00:00:00Z", dec!(1), dec!(5000000)),
                sell("2026-06-01T00:00:00Z", dec!(1), dec!(11000000)),
            ],
        )
    }

    #[test]
    fn each_years_closing_position_opens_the_next() {
        // The reason years cannot be computed independently.
        let result = two_years().run(&prices()).unwrap();

        assert_eq!(result.years.len(), 2);
        assert_eq!(result.years[0].report.year, 2025);
        assert_eq!(result.years[0].report.realized_gain, Decimal::ZERO);

        // 2026 sells a coin bought in 2025 for 5,000,000.
        assert_eq!(result.years[1].report.year, 2026);
        assert_eq!(result.years[1].report.realized_gain, dec!(6000000));
    }

    #[test]
    fn the_opening_position_of_a_later_year_carries_its_cost() {
        let result = two_years().run(&prices()).unwrap();
        let opening = &result.years[1].report.opening_holdings;
        assert_eq!(opening["BTC"].quantity, dec!(1));
        assert_eq!(opening["BTC"].cost, dec!(5000000));
    }

    #[test]
    fn asking_for_one_year_still_carries_the_history_before_it() {
        // The trap this exists to avoid: 2026 alone would report the whole
        // 11,000,000 as gain.
        let report = two_years().report_for(2026, &prices()).unwrap();
        assert_eq!(report.realized_gain, dec!(6000000));
    }

    #[test]
    fn a_year_with_no_transactions_is_not_reported() {
        let result = two_years().run(&prices()).unwrap();
        assert!(result.year(2024).is_none());
    }

    #[test]
    fn the_final_holdings_are_what_is_held_now() {
        let ledger = Ledger::new(
            LedgerSettings {
                method: Method::MovingAverage,
                ..LedgerSettings::default()
            },
            vec![
                buy("2025-06-01T00:00:00Z", dec!(2), dec!(10000000)),
                sell("2026-06-01T00:00:00Z", dec!(1), dec!(11000000)),
            ],
        );

        let result = ledger.run(&prices()).unwrap();
        assert_eq!(result.holdings["BTC"].quantity, dec!(1));
        assert_eq!(result.holdings["BTC"].cost, dec!(5000000));
    }

    #[test]
    fn the_portfolio_values_what_the_history_left_behind() {
        let ledger = Ledger::new(
            LedgerSettings {
                method: Method::MovingAverage,
                ..LedgerSettings::default()
            },
            vec![buy("2025-06-01T00:00:00Z", dec!(1), dec!(5000000))],
        );

        let portfolio = ledger
            .portfolio(&prices(), at("2026-12-01T00:00:00Z"))
            .unwrap();

        assert_eq!(portfolio.positions.len(), 1);
        assert_eq!(portfolio.total_cost, dec!(5000000));
        assert_eq!(portfolio.total_value, dec!(12000000));
        assert_eq!(portfolio.total_unrealized, dec!(7000000));
    }

    #[test]
    fn a_simulation_reports_the_effect_on_this_year_only() {
        // Including prior years would inflate the before-and-after figures and
        // make a small trade look like it moved the total enormously.
        let ledger = Ledger::new(
            LedgerSettings {
                method: Method::MovingAverage,
                ..LedgerSettings::default()
            },
            vec![
                buy("2025-06-01T00:00:00Z", dec!(2), dec!(10000000)),
                sell("2026-06-01T00:00:00Z", dec!(1), dec!(11000000)),
            ],
        );

        let outcome = ledger
            .simulate(
                &ProposedTrade {
                    at: Some(at("2026-12-01T00:00:00Z")),
                    ..ProposedTrade::sell("BTC", dec!(1))
                },
                &prices(),
            )
            .unwrap();

        // 2026 already realised 6,000,000 on the first coin.
        assert_eq!(outcome.year_gain_before, dec!(6000000));
        // The second coin cost 5,000,000 and is worth 12,000,000.
        assert_eq!(outcome.gain, dec!(7000000));
        assert_eq!(outcome.year_gain_after, dec!(13000000));
    }

    #[test]
    fn the_input_order_of_a_history_does_not_matter() {
        let forwards = Ledger::new(
            LedgerSettings {
                method: Method::MovingAverage,
                ..LedgerSettings::default()
            },
            vec![
                buy("2025-06-01T00:00:00Z", dec!(1), dec!(5000000)),
                sell("2026-06-01T00:00:00Z", dec!(1), dec!(11000000)),
            ],
        );
        let backwards = Ledger::new(
            LedgerSettings {
                method: Method::MovingAverage,
                ..LedgerSettings::default()
            },
            vec![
                sell("2026-06-01T00:00:00Z", dec!(1), dec!(11000000)),
                buy("2025-06-01T00:00:00Z", dec!(1), dec!(5000000)),
            ],
        );

        assert_eq!(
            forwards.run(&prices()).unwrap(),
            backwards.run(&prices()).unwrap()
        );
    }

    #[test]
    fn a_year_that_could_not_be_computed_is_named() {
        let ledger = Ledger::new(
            LedgerSettings {
                method: Method::MovingAverage,
                ..LedgerSettings::default()
            },
            vec![Transaction::new(
                at("2026-06-01T00:00:00Z"),
                TxKind::Staking,
                "MYSTERY",
                dec!(100),
                Venue::exchange("binance"),
            )],
        );

        let result = ledger.run(&prices()).unwrap();
        assert_eq!(result.incomplete_years(), vec![2026]);
    }

    #[test]
    fn an_empty_history_produces_no_years_rather_than_failing() {
        let ledger = Ledger::new(LedgerSettings::default(), Vec::new());
        let result = ledger.run(&prices()).unwrap();
        assert!(result.years.is_empty());
        assert!(result.holdings.is_empty());
        assert!(result.latest().is_none());
    }

    #[test]
    fn the_default_method_is_the_one_the_nta_assumes() {
        // 総平均法 applies unless an election was filed, so defaulting to the
        // other would quietly report figures the user did not elect.
        assert_eq!(LedgerSettings::default().method, Method::TotalAverage);
        assert_eq!(LedgerSettings::default().timezone, "Asia/Tokyo");
    }
}
