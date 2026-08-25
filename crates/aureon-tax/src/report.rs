//! The figures a return needs, and the working that produced them.
//!
//! A tax report is only useful if it can be checked. So an [`AnnualReport`]
//! carries not just the totals but the method used, the breakdowns behind
//! them, the closing position that opens next year, and — most importantly —
//! everything that could **not** be computed.
//!
//! # This is not tax advice
//!
//! It computes 雑所得 from crypto activity. It knows nothing about a user's
//! salary, deductions, other income, or which elections they have filed, and
//! it does not apply a tax rate. Producing a "tax owed" figure would require
//! all of that and would be wrong for almost everyone.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, TimeZone, Utc};
use chrono_tz::Tz;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::cost_basis::{to_filing_precision, Calculation, Holding, Method};
use crate::transaction::{Asset, Transaction, TxKind};

/// A tax year in a particular jurisdiction's calendar.
///
/// Japan's runs 1 January to 31 December in JST. The zone is part of the
/// definition, not a formatting detail: a trade at 08:00 UTC on 1 January is
/// 17:00 JST on 1 January, but one at 16:00 UTC on 31 December is already
/// 1 January in Tokyo and belongs to the *next* year.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaxYear {
    pub year: i32,
    /// IANA zone the year's boundaries are measured in.
    pub timezone: String,
}

impl TaxYear {
    /// A Japanese tax year.
    pub fn japan(year: i32) -> Self {
        Self {
            year,
            timezone: "Asia/Tokyo".to_string(),
        }
    }

    pub fn utc(year: i32) -> Self {
        Self {
            year,
            timezone: "UTC".to_string(),
        }
    }

    fn zone(&self) -> Tz {
        self.timezone.parse().unwrap_or(chrono_tz::UTC)
    }

    /// First instant of the year, in UTC.
    pub fn start(&self) -> DateTime<Utc> {
        let zone = self.zone();
        zone.with_ymd_and_hms(self.year, 1, 1, 0, 0, 0)
            .single()
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(Utc::now)
    }

    /// First instant of the *next* year, in UTC. Exclusive upper bound.
    pub fn end(&self) -> DateTime<Utc> {
        let zone = self.zone();
        zone.with_ymd_and_hms(self.year + 1, 1, 1, 0, 0, 0)
            .single()
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(Utc::now)
    }

    /// Whether a moment falls in this year.
    pub fn contains(&self, at: DateTime<Utc>) -> bool {
        at >= self.start() && at < self.end()
    }

    /// Split transactions into those before this year and those in it.
    ///
    /// The earlier ones are needed to build the opening position; a year run
    /// without them overstates its gain by everything unrealised at the start.
    pub fn partition<'a>(
        &self,
        transactions: &'a [Transaction],
    ) -> (Vec<&'a Transaction>, Vec<&'a Transaction>) {
        let start = self.start();
        let end = self.end();
        let mut before = Vec::new();
        let mut during = Vec::new();

        for transaction in transactions {
            if transaction.timestamp < start {
                before.push(transaction);
            } else if transaction.timestamp < end {
                during.push(transaction);
            }
        }
        (before, during)
    }
}

/// A per-venue line in the breakdown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VenueSummary {
    pub venue: String,
    pub gain: Decimal,
    pub disposals: usize,
}

/// A per-asset line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetSummary {
    pub asset: Asset,
    pub gain: Decimal,
    pub proceeds: Decimal,
    pub cost: Decimal,
    pub disposals: usize,
}

/// Income grouped by what produced it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IncomeSummary {
    pub kind: TxKind,
    pub value: Decimal,
    pub events: usize,
}

/// Everything a return needs for one year.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnualReport {
    pub year: i32,
    pub timezone: String,
    pub base_currency: Asset,
    /// The method used. A figure without one cannot be checked.
    pub method: Method,
    pub method_name_ja: String,

    /// Realised gains, net of losses, rounded to filing precision.
    pub realized_gain: Decimal,
    /// Income recognised on receipt.
    pub income: Decimal,
    /// 雑所得 from crypto: the two together.
    pub taxable_total: Decimal,

    /// Gross proceeds and gross cost, which some filings ask for separately.
    pub total_proceeds: Decimal,
    pub total_cost: Decimal,

    pub by_asset: Vec<AssetSummary>,
    pub by_venue: Vec<VenueSummary>,
    pub by_income_kind: Vec<IncomeSummary>,

    /// Position at 31 December, which opens the next year.
    pub closing_holdings: BTreeMap<String, Holding>,
    /// Position at 1 January, carried in.
    pub opening_holdings: BTreeMap<String, Holding>,

    pub disposals: usize,
    pub transactions_in_year: usize,

    /// Anything that could not be computed, named.
    ///
    /// A report is not filed from a total that quietly excluded something, so
    /// this being non-empty is a blocking state for a client to present.
    pub unresolved: Vec<String>,
    /// Things the figures depend on that a user should check.
    pub warnings: Vec<String>,
}

impl AnnualReport {
    /// Whether every transaction in the year was computed.
    pub fn is_filable(&self) -> bool {
        self.unresolved.is_empty()
    }

    /// A one-line summary, in the language asked for.
    ///
    /// Deliberately states the method: the same trades give different figures
    /// under 総平均法 and 移動平均法, so a number without one is ambiguous.
    pub fn headline(&self, language: &str) -> String {
        if language == "ja" {
            format!(
                "{}年の暗号資産による雑所得は {} 円です（{}、実現損益 {} 円＋収入 {} 円）。",
                self.year,
                format_amount(self.taxable_total),
                self.method_name_ja,
                format_amount(self.realized_gain),
                format_amount(self.income),
            )
        } else {
            format!(
                "Crypto miscellaneous income for {} is {} {} ({}: {} realised plus {} income).",
                self.year,
                format_amount(self.taxable_total),
                self.base_currency,
                self.method.as_str().replace('_', " "),
                format_amount(self.realized_gain),
                format_amount(self.income),
            )
        }
    }
}

/// Group with thousands separators, keeping a leading minus.
fn format_amount(value: Decimal) -> String {
    let negative = value.is_sign_negative();
    let digits = value.abs().round_dp(0).to_string();
    let grouped: String = digits
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(",");
    if negative {
        format!("-{grouped}")
    } else {
        grouped
    }
}

/// Build the report for one year from a completed calculation.
///
/// `opening` is the position carried in, and `calculation` must have been run
/// over the year's transactions with that opening — the report does not
/// recompute, it presents.
pub fn annual(
    year: &TaxYear,
    calculation: &Calculation,
    opening: &BTreeMap<String, Holding>,
    transactions_in_year: usize,
) -> AnnualReport {
    let mut by_asset: BTreeMap<String, AssetSummary> = BTreeMap::new();
    for entry in &calculation.realized {
        let summary = by_asset
            .entry(entry.asset.as_str().to_string())
            .or_insert_with(|| AssetSummary {
                asset: entry.asset.clone(),
                gain: Decimal::ZERO,
                proceeds: Decimal::ZERO,
                cost: Decimal::ZERO,
                disposals: 0,
            });
        summary.gain += entry.gain;
        summary.proceeds += entry.proceeds;
        summary.cost += entry.cost;
        summary.disposals += 1;
    }

    let mut by_venue: BTreeMap<String, VenueSummary> = BTreeMap::new();
    for entry in &calculation.realized {
        let summary = by_venue
            .entry(entry.venue.clone())
            .or_insert_with(|| VenueSummary {
                venue: entry.venue.clone(),
                gain: Decimal::ZERO,
                disposals: 0,
            });
        summary.gain += entry.gain;
        summary.disposals += 1;
    }

    let mut by_income_kind: BTreeMap<&'static str, IncomeSummary> = BTreeMap::new();
    for entry in &calculation.income {
        let summary = by_income_kind
            .entry(entry.kind.as_str())
            .or_insert_with(|| IncomeSummary {
                kind: entry.kind,
                value: Decimal::ZERO,
                events: 0,
            });
        summary.value += entry.value;
        summary.events += 1;
    }

    let mut warnings = Vec::new();

    // 総平均法 pools the whole year, so a figure produced before the year ends
    // will change as more transactions arrive. Saying so is the difference
    // between a provisional number and a wrong one.
    if calculation.method == Method::TotalAverage && Utc::now() < year.end() {
        warnings.push(
            "This year is not over. Under 総平均法 the average cost pools every \
             acquisition in the year, so these figures will change as more \
             transactions are added."
                .to_string(),
        );
    }

    // A holding that went negative means a missing deposit, and every disposal
    // of that asset priced against a basis that was never acquired.
    for holding in calculation.holdings.values() {
        if holding.quantity.is_sign_negative() {
            warnings.push(format!(
                "More {} was disposed of than was ever acquired. A deposit is probably \
                 missing, and the gain on {} is overstated until it is added.",
                holding.asset, holding.asset
            ));
        }
    }

    if opening.is_empty() && transactions_in_year > 0 {
        warnings.push(
            "No position was carried in from before this year. If you held anything on \
             1 January, import its purchase history — otherwise the gain on it is \
             overstated by its entire cost."
                .to_string(),
        );
    }

    // Ordered largest-gain first: that is what a reader is looking for.
    let mut assets: Vec<AssetSummary> = by_asset.into_values().collect();
    assets.sort_by_key(|summary| std::cmp::Reverse(summary.gain.abs()));

    let mut venues: Vec<VenueSummary> = by_venue.into_values().collect();
    venues.sort_by_key(|summary| std::cmp::Reverse(summary.gain.abs()));

    AnnualReport {
        year: year.year,
        timezone: year.timezone.clone(),
        base_currency: calculation.base_currency.clone(),
        method: calculation.method,
        method_name_ja: calculation.method.japanese_name().to_string(),

        // Rounded once, at the end. Rounding every disposal would drift by
        // hundreds of yen across a busy year, in a direction nobody chose.
        realized_gain: to_filing_precision(calculation.total_gain()),
        income: to_filing_precision(calculation.total_income()),
        taxable_total: to_filing_precision(calculation.taxable_total()),

        total_proceeds: to_filing_precision(
            calculation
                .realized
                .iter()
                .map(|entry| entry.proceeds)
                .sum(),
        ),
        total_cost: to_filing_precision(calculation.realized.iter().map(|entry| entry.cost).sum()),

        by_asset: assets,
        by_venue: venues,
        by_income_kind: by_income_kind.into_values().collect(),

        closing_holdings: calculation.holdings.clone(),
        opening_holdings: opening.clone(),

        disposals: calculation.realized.len(),
        transactions_in_year,

        unresolved: calculation.unresolved.clone(),
        warnings,
    }
}

/// Realised gains as CSV, one row per disposal.
///
/// The working behind the total, in the form an accountant will ask for. Every
/// row carries the unit cost used, so a figure can be traced back to a method
/// rather than taken on trust.
pub fn realized_csv(calculation: &Calculation) -> String {
    let mut out =
        String::from("timestamp,asset,kind,venue,quantity,unit_cost,cost,proceeds,gain\n");
    for entry in &calculation.realized {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            entry.timestamp.to_rfc3339(),
            entry.asset,
            entry.kind.as_str(),
            // Quoted: venue labels contain commas.
            quote(&entry.venue),
            entry.quantity,
            entry.unit_cost,
            entry.cost,
            entry.proceeds,
            entry.gain,
        ));
    }
    out
}

/// Income events as CSV.
pub fn income_csv(calculation: &Calculation) -> String {
    let mut out = String::from("timestamp,asset,kind,quantity,value\n");
    for entry in &calculation.income {
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            entry.timestamp.to_rfc3339(),
            entry.asset,
            entry.kind.as_str(),
            entry.quantity,
            entry.value,
        ));
    }
    out
}

fn quote(value: &str) -> String {
    if value.contains(',') || value.contains('"') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Every year the transactions span, oldest first.
///
/// Reports are produced per year but computed in sequence, because each year's
/// closing position opens the next.
pub fn years_covered(transactions: &[Transaction], timezone: &str) -> Vec<TaxYear> {
    let zone: Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    let mut years: Vec<i32> = transactions
        .iter()
        .map(|transaction| transaction.timestamp.with_timezone(&zone).year())
        .collect();
    years.sort_unstable();
    years.dedup();
    years
        .into_iter()
        .map(|year| TaxYear {
            year,
            timezone: timezone.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_japanese_year_is_measured_in_tokyo_time() {
        // 2026 in JST starts at 15:00 UTC on 31 December 2025.
        let year = TaxYear::japan(2026);
        assert_eq!(year.start().to_rfc3339(), "2025-12-31T15:00:00+00:00");
        assert_eq!(year.end().to_rfc3339(), "2026-12-31T15:00:00+00:00");
    }

    #[test]
    fn a_trade_late_on_new_years_eve_utc_belongs_to_the_next_japanese_year() {
        // 16:00 UTC on 31 December is already 1 January in Tokyo. Measuring
        // the year in UTC would put it in the wrong return.
        let year = TaxYear::japan(2026);
        assert!(!year.contains(at("2026-12-31T16:00:00Z")));
        assert!(TaxYear::japan(2027).contains(at("2026-12-31T16:00:00Z")));
    }

    #[test]
    fn a_trade_early_on_new_years_day_utc_belongs_to_the_year_it_is_in_tokyo() {
        let year = TaxYear::japan(2026);
        assert!(year.contains(at("2025-12-31T15:00:00Z")));
        assert!(!TaxYear::japan(2025).contains(at("2025-12-31T15:00:00Z")));
    }

    #[test]
    fn a_utc_year_uses_utc_boundaries() {
        let year = TaxYear::utc(2026);
        assert_eq!(year.start().to_rfc3339(), "2026-01-01T00:00:00+00:00");
        assert!(year.contains(at("2026-12-31T23:59:59Z")));
    }

    #[test]
    fn partitioning_separates_the_history_that_opens_the_year() {
        use crate::transaction::Venue;

        let year = TaxYear::japan(2026);
        let earlier = Transaction::new(
            at("2025-06-01T00:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(1),
            Venue::exchange("bitflyer"),
        );
        let during = Transaction::new(
            at("2026-06-01T00:00:00Z"),
            TxKind::Sell,
            "BTC",
            dec!(1),
            Venue::exchange("bitflyer"),
        );
        let later = Transaction::new(
            at("2027-06-01T00:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(1),
            Venue::exchange("bitflyer"),
        );

        let all = [earlier, during, later];
        let (before, inside) = year.partition(&all);
        assert_eq!(before.len(), 1);
        assert_eq!(inside.len(), 1);
    }

    #[test]
    fn the_years_a_history_spans_are_listed_oldest_first() {
        use crate::transaction::Venue;

        let transactions: Vec<Transaction> = ["2024-06-01", "2026-03-01", "2024-09-01"]
            .iter()
            .map(|date| {
                let moment = format!("{date}T00:00:00Z");
                Transaction::new(
                    at(&moment),
                    TxKind::Buy,
                    "BTC",
                    dec!(1),
                    Venue::exchange("bitflyer"),
                )
            })
            .collect();

        let years = years_covered(&transactions, "Asia/Tokyo");
        assert_eq!(
            years.iter().map(|year| year.year).collect::<Vec<_>>(),
            vec![2024, 2026]
        );
    }

    #[test]
    fn amounts_are_grouped_for_reading() {
        assert_eq!(format_amount(dec!(1234567)), "1,234,567");
        assert_eq!(format_amount(dec!(-1234567)), "-1,234,567");
        assert_eq!(format_amount(dec!(123)), "123");
        assert_eq!(format_amount(dec!(0)), "0");
    }

    #[test]
    fn a_venue_label_containing_a_comma_is_quoted_in_the_csv() {
        // Otherwise one venue becomes two columns and every later field shifts.
        assert_eq!(quote("Binance, main"), "\"Binance, main\"");
        assert_eq!(quote("bitflyer"), "bitflyer");
    }
}
