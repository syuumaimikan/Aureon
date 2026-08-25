//! Describing an exchange's CSV, rather than writing code for each one.
//!
//! There are dozens of exchanges and every one exports a different shape. A
//! parser per exchange would be dozens of near-identical functions, each with
//! its own bugs and its own tests. A [`CsvFormat`] is data instead: which
//! column holds what, how the dates are written, what the venue calls a swap.
//! Adding an exchange is then a table entry, and every one benefits from a fix
//! made to the single parser.
//!
//! # Time zones are the trap
//!
//! Japanese exchanges export local time with no offset marker: `2026/03/01
//! 09:00:00` means 09:00 JST, which is 00:00 UTC. Reading that as UTC shifts
//! every transaction nine hours — which moves the ones near midnight on 31
//! December into the wrong tax year, and silently changes what someone owes.
//! So a format states its zone, and there is no default.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::error::{TaxError, TaxResult};
use crate::transaction::TxKind;

/// Which column a value comes from.
///
/// Exchanges rename columns between export versions, so a field names every
/// spelling it has been seen under and the first one present wins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Column {
    /// Header names to look for, in order of preference.
    pub names: Vec<String>,
    /// Whether a row without this column can still be read.
    #[serde(default)]
    pub required: bool,
}

impl Column {
    pub fn any(names: &[&str]) -> Self {
        Self {
            names: names.iter().map(|name| name.to_string()).collect(),
            required: false,
        }
    }

    pub fn required(names: &[&str]) -> Self {
        Self {
            names: names.iter().map(|name| name.to_string()).collect(),
            required: true,
        }
    }
}

/// How one exchange's export is laid out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CsvFormat {
    /// `bitflyer`, `binance`. Also the venue id.
    pub id: String,
    pub label: String,

    /// The zone the timestamps are written in.
    ///
    /// No default on purpose: guessing UTC for a JST export moves every
    /// year-end transaction into the wrong tax year.
    pub timezone: String,

    /// `strftime` patterns to try, in order.
    pub timestamp_formats: Vec<String>,

    pub timestamp: Column,
    pub kind: Column,
    pub base_asset: Column,
    pub base_amount: Column,
    pub quote_asset: Column,
    pub quote_amount: Column,
    pub fee_asset: Column,
    pub fee_amount: Column,

    /// What this venue calls each transaction type.
    ///
    /// Matched case-insensitively. A row whose type is not listed is reported
    /// rather than guessed: quietly filing an unknown row as a "trade" would
    /// put a fabricated disposal in someone's tax return.
    pub kind_map: BTreeMap<String, TxKind>,

    /// A single amount column that is negative for disposals.
    ///
    /// Some exchanges have one signed column instead of separate in and out
    /// columns. When set, a negative amount flips a buy into a sell.
    #[serde(default)]
    pub signed_amounts: bool,

    /// One row per asset movement rather than one row per trade.
    ///
    /// Binance and Kraken export a ledger: buying ETH with USDT is two rows,
    /// `+10 ETH` and `-30000 USDT`, sharing a timestamp. A trade-style export
    /// puts both sides on one row instead.
    ///
    /// The distinction matters because a ledger row on its own cannot be
    /// valued — `+10 ETH` says nothing about what was paid — so ledger rows
    /// are paired back into trades after reading. Treating a ledger export as
    /// trade-style rejects every row for having no counterparty.
    #[serde(default)]
    pub ledger_style: bool,
}

impl CsvFormat {
    /// Parse a timestamp in this format's zone.
    pub fn parse_timestamp(&self, raw: &str) -> TaxResult<DateTime<Utc>> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(TaxError::Import("a row has no timestamp".to_string()));
        }

        // An explicit offset in the value beats the format's zone: if the
        // export bothered to say, it is authoritative.
        if let Ok(parsed) = DateTime::parse_from_rfc3339(raw) {
            return Ok(parsed.with_timezone(&Utc));
        }

        let zone: Tz = self.timezone.parse().map_err(|_| {
            TaxError::Import(format!(
                "'{}' is not a time zone this build knows",
                self.timezone
            ))
        })?;

        for pattern in &self.timestamp_formats {
            if let Ok(naive) = NaiveDateTime::parse_from_str(raw, pattern) {
                // A local time can be ambiguous across a DST change. Taking
                // the earlier of the two is a choice, but it is a stated one —
                // and JST, where most of this matters, has no DST at all.
                return match zone.from_local_datetime(&naive) {
                    chrono::LocalResult::Single(value) => Ok(value.with_timezone(&Utc)),
                    chrono::LocalResult::Ambiguous(earlier, _) => Ok(earlier.with_timezone(&Utc)),
                    chrono::LocalResult::None => Err(TaxError::Import(format!(
                        "'{raw}' is a local time that does not exist in {}",
                        self.timezone
                    ))),
                };
            }
            // Some exports carry a date with no time.
            if let Ok(date) = chrono::NaiveDate::parse_from_str(raw, pattern) {
                let naive = date.and_hms_opt(0, 0, 0).expect("midnight always exists");
                if let chrono::LocalResult::Single(value) = zone.from_local_datetime(&naive) {
                    return Ok(value.with_timezone(&Utc));
                }
            }
        }

        Err(TaxError::Import(format!(
            "could not read '{raw}' as a date — expected one of: {}",
            self.timestamp_formats.join(", ")
        )))
    }

    /// The transaction kind this venue's label means.
    pub fn parse_kind(&self, raw: &str) -> Option<TxKind> {
        let needle = raw.trim().to_lowercase();
        if let Some(kind) = self.kind_map.get(&needle) {
            return Some(*kind);
        }
        // Fall back to the shared vocabulary, so a venue whose table is
        // incomplete still reads the obvious ones.
        needle.parse().ok()
    }
}

/// The formats this build ships.
///
/// Ordered so the most-used Japanese venues come first, since a JST export
/// read as UTC is the failure this module exists to prevent.
pub fn built_in() -> Vec<CsvFormat> {
    vec![
        bitflyer(),
        coincheck(),
        bitbank(),
        gmo_coin(),
        binance(),
        bybit(),
        kraken(),
        generic(),
    ]
}

/// Look up a format by id.
pub fn find(id: &str) -> Option<CsvFormat> {
    let needle = id.trim().to_lowercase();
    built_in().into_iter().find(|format| format.id == needle)
}

fn map(pairs: &[(&str, TxKind)]) -> BTreeMap<String, TxKind> {
    pairs
        .iter()
        .map(|(label, kind)| (label.to_lowercase(), *kind))
        .collect()
}

/// Aureon's own format, and the target for a hand-built file.
///
/// Deliberately explicit: UTC with an offset, English column names, one row
/// per event. Anything an exchange adapter cannot express can be written by
/// hand in this shape.
pub fn generic() -> CsvFormat {
    CsvFormat {
        id: "generic".to_string(),
        label: "Aureon (generic)".to_string(),
        timezone: "UTC".to_string(),
        timestamp_formats: vec![
            "%Y-%m-%dT%H:%M:%S".to_string(),
            "%Y-%m-%d %H:%M:%S".to_string(),
            "%Y-%m-%d".to_string(),
        ],
        timestamp: Column::required(&["timestamp", "datetime", "date", "日時"]),
        kind: Column::required(&["type", "kind", "action", "種別"]),
        base_asset: Column::required(&["asset", "base_asset", "currency", "通貨"]),
        base_amount: Column::required(&["amount", "base_amount", "quantity", "数量"]),
        quote_asset: Column::any(&["quote_asset", "counter_asset", "対価通貨"]),
        quote_amount: Column::any(&["quote_amount", "counter_amount", "対価数量"]),
        fee_asset: Column::any(&["fee_asset", "fee_currency", "手数料通貨"]),
        fee_amount: Column::any(&["fee", "fee_amount", "手数料"]),
        kind_map: map(&[
            ("buy", TxKind::Buy),
            ("sell", TxKind::Sell),
            ("trade", TxKind::Trade),
            ("deposit", TxKind::Deposit),
            ("withdrawal", TxKind::Withdrawal),
            ("staking", TxKind::Staking),
            ("lending", TxKind::Lending),
            ("airdrop", TxKind::Airdrop),
            ("mining", TxKind::Mining),
            ("bonus", TxKind::Bonus),
            ("fee", TxKind::Fee),
            ("gas_fee", TxKind::GasFee),
            ("nft_buy", TxKind::NftBuy),
            ("nft_sell", TxKind::NftSell),
            ("gift", TxKind::Gift),
            ("lost", TxKind::Lost),
        ]),
        signed_amounts: false,
        ledger_style: false,
    }
}

fn bitflyer() -> CsvFormat {
    CsvFormat {
        id: "bitflyer".to_string(),
        label: "bitFlyer".to_string(),
        // Exported in JST with no offset marker.
        timezone: "Asia/Tokyo".to_string(),
        timestamp_formats: vec![
            "%Y/%m/%d %H:%M:%S".to_string(),
            "%Y-%m-%d %H:%M:%S".to_string(),
        ],
        timestamp: Column::required(&["取引日時", "Trade Date", "日時"]),
        kind: Column::required(&["取引種別", "Trade Type", "種別"]),
        base_asset: Column::required(&["通貨1", "Currency 1", "通貨"]),
        base_amount: Column::required(&["通貨1数量", "Currency 1 Amount", "数量"]),
        quote_asset: Column::any(&["通貨2", "Currency 2"]),
        quote_amount: Column::any(&["通貨2数量", "Currency 2 Amount"]),
        fee_asset: Column::any(&["手数料通貨", "Fee Currency"]),
        fee_amount: Column::any(&["手数料", "Fee", "通貨1手数料"]),
        kind_map: map(&[
            ("買い", TxKind::Buy),
            ("売り", TxKind::Sell),
            ("buy", TxKind::Buy),
            ("sell", TxKind::Sell),
            ("入金", TxKind::Deposit),
            ("出金", TxKind::Withdrawal),
            ("預入", TxKind::Deposit),
            ("送付", TxKind::Withdrawal),
            ("受取", TxKind::Deposit),
            ("手数料", TxKind::Fee),
            ("売買手数料", TxKind::Fee),
        ]),
        signed_amounts: true,
        ledger_style: false,
    }
}

fn coincheck() -> CsvFormat {
    CsvFormat {
        id: "coincheck".to_string(),
        label: "Coincheck".to_string(),
        timezone: "Asia/Tokyo".to_string(),
        timestamp_formats: vec![
            "%Y-%m-%d %H:%M:%S".to_string(),
            "%Y/%m/%d %H:%M:%S".to_string(),
        ],
        timestamp: Column::required(&["時間", "time", "日時"]),
        kind: Column::required(&["取引種別", "operation", "種別"]),
        base_asset: Column::required(&["通貨", "currency"]),
        base_amount: Column::required(&["数量", "amount"]),
        quote_asset: Column::any(&["決済通貨", "settlement_currency"]),
        quote_amount: Column::any(&["決済金額", "settlement_amount"]),
        fee_asset: Column::any(&["手数料通貨", "fee_currency"]),
        fee_amount: Column::any(&["手数料", "fee"]),
        kind_map: map(&[
            ("購入", TxKind::Buy),
            ("売却", TxKind::Sell),
            ("buy", TxKind::Buy),
            ("sell", TxKind::Sell),
            ("受取", TxKind::Deposit),
            ("送金", TxKind::Withdrawal),
            ("入金", TxKind::Deposit),
            ("出金", TxKind::Withdrawal),
        ]),
        signed_amounts: true,
        ledger_style: false,
    }
}

fn bitbank() -> CsvFormat {
    CsvFormat {
        id: "bitbank".to_string(),
        label: "bitbank".to_string(),
        timezone: "Asia/Tokyo".to_string(),
        timestamp_formats: vec![
            "%Y/%m/%d %H:%M:%S".to_string(),
            "%Y-%m-%d %H:%M:%S".to_string(),
        ],
        timestamp: Column::required(&["日時", "Date", "取引日時"]),
        kind: Column::required(&["売買", "Side", "種別"]),
        base_asset: Column::required(&["通貨ペア", "Pair", "通貨"]),
        base_amount: Column::required(&["数量", "Amount"]),
        quote_asset: Column::any(&["決済通貨", "Quote"]),
        quote_amount: Column::any(&["金額", "Total"]),
        fee_asset: Column::any(&["手数料通貨", "Fee Currency"]),
        fee_amount: Column::any(&["手数料", "Fee"]),
        kind_map: map(&[
            ("買", TxKind::Buy),
            ("売", TxKind::Sell),
            ("buy", TxKind::Buy),
            ("sell", TxKind::Sell),
        ]),
        signed_amounts: false,
        ledger_style: false,
    }
}

fn gmo_coin() -> CsvFormat {
    CsvFormat {
        id: "gmocoin".to_string(),
        label: "GMOコイン".to_string(),
        timezone: "Asia/Tokyo".to_string(),
        timestamp_formats: vec![
            "%Y/%m/%d %H:%M:%S".to_string(),
            "%Y-%m-%d %H:%M:%S".to_string(),
        ],
        timestamp: Column::required(&["日時", "約定日時"]),
        kind: Column::required(&["売買区分", "取引区分", "種別"]),
        base_asset: Column::required(&["銘柄名", "通貨"]),
        base_amount: Column::required(&["約定数量", "数量"]),
        quote_asset: Column::any(&["決済通貨"]),
        quote_amount: Column::any(&["約定金額", "金額"]),
        fee_asset: Column::any(&["手数料通貨"]),
        fee_amount: Column::any(&["手数料"]),
        kind_map: map(&[
            ("買", TxKind::Buy),
            ("売", TxKind::Sell),
            ("買付", TxKind::Buy),
            ("売付", TxKind::Sell),
            ("預入", TxKind::Deposit),
            ("払出", TxKind::Withdrawal),
        ]),
        signed_amounts: false,
        ledger_style: false,
    }
}

fn binance() -> CsvFormat {
    CsvFormat {
        id: "binance".to_string(),
        label: "Binance".to_string(),
        // Binance exports UTC and says so in the header.
        timezone: "UTC".to_string(),
        timestamp_formats: vec![
            "%Y-%m-%d %H:%M:%S".to_string(),
            "%Y-%m-%dT%H:%M:%S".to_string(),
        ],
        timestamp: Column::required(&["UTC_Time", "Date(UTC)", "Time", "Date"]),
        kind: Column::required(&["Operation", "Type", "Side"]),
        base_asset: Column::required(&["Coin", "Asset", "Currency"]),
        base_amount: Column::required(&["Change", "Amount", "Executed"]),
        quote_asset: Column::any(&["Quote Asset", "Fee Coin"]),
        quote_amount: Column::any(&["Amount", "Total"]),
        fee_asset: Column::any(&["Fee Coin", "Fee Currency"]),
        fee_amount: Column::any(&["Fee"]),
        kind_map: map(&[
            ("buy", TxKind::Buy),
            ("sell", TxKind::Sell),
            ("transaction buy", TxKind::Buy),
            ("transaction sold", TxKind::Sell),
            ("transaction spend", TxKind::Sell),
            ("transaction revenue", TxKind::Buy),
            ("deposit", TxKind::Deposit),
            ("withdraw", TxKind::Withdrawal),
            ("staking rewards", TxKind::Staking),
            ("simple earn flexible interest", TxKind::Lending),
            ("savings interest", TxKind::Lending),
            ("distribution", TxKind::Airdrop),
            ("airdrop assistant", TxKind::Airdrop),
            ("referral commission", TxKind::Bonus),
            ("commission rebate", TxKind::Bonus),
            ("fee", TxKind::Fee),
        ]),
        signed_amounts: true,
        ledger_style: true,
    }
}

fn bybit() -> CsvFormat {
    CsvFormat {
        id: "bybit".to_string(),
        label: "Bybit".to_string(),
        timezone: "UTC".to_string(),
        timestamp_formats: vec![
            "%Y-%m-%d %H:%M:%S".to_string(),
            "%Y-%m-%dT%H:%M:%S".to_string(),
        ],
        timestamp: Column::required(&["Time(UTC)", "Timestamp", "Time"]),
        kind: Column::required(&["Type", "Side", "Transaction Type"]),
        base_asset: Column::required(&["Currency", "Coin", "Token"]),
        base_amount: Column::required(&["Quantity", "Change", "Amount"]),
        quote_asset: Column::any(&["Quote Coin"]),
        quote_amount: Column::any(&["Filled Value", "Total"]),
        fee_asset: Column::any(&["Fee Coin", "Fee Currency"]),
        fee_amount: Column::any(&["Fee", "Trading Fee"]),
        kind_map: map(&[
            ("buy", TxKind::Buy),
            ("sell", TxKind::Sell),
            ("deposit", TxKind::Deposit),
            ("withdraw", TxKind::Withdrawal),
            ("withdrawal", TxKind::Withdrawal),
            ("staking", TxKind::Staking),
            ("earn", TxKind::Lending),
        ]),
        signed_amounts: true,
        ledger_style: true,
    }
}

fn kraken() -> CsvFormat {
    CsvFormat {
        id: "kraken".to_string(),
        label: "Kraken".to_string(),
        timezone: "UTC".to_string(),
        timestamp_formats: vec!["%Y-%m-%d %H:%M:%S".to_string()],
        timestamp: Column::required(&["time"]),
        kind: Column::required(&["type"]),
        base_asset: Column::required(&["asset"]),
        base_amount: Column::required(&["amount"]),
        quote_asset: Column::any(&["quote"]),
        quote_amount: Column::any(&["cost"]),
        fee_asset: Column::any(&["fee_asset"]),
        fee_amount: Column::any(&["fee"]),
        kind_map: map(&[
            ("trade", TxKind::Trade),
            ("buy", TxKind::Buy),
            ("sell", TxKind::Sell),
            ("deposit", TxKind::Deposit),
            ("withdrawal", TxKind::Withdrawal),
            ("staking", TxKind::Staking),
            ("earn", TxKind::Lending),
            ("transfer", TxKind::Deposit),
        ]),
        signed_amounts: true,
        ledger_style: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_japanese_export_is_read_as_local_time_not_utc() {
        // The whole reason a format states its zone. Read as UTC, this row
        // would land nine hours later — which for a 31 December trade means
        // the wrong tax year and a different amount owed.
        let parsed = bitflyer().parse_timestamp("2026/03/01 09:00:00").unwrap();
        assert_eq!(parsed.to_rfc3339(), "2026-03-01T00:00:00+00:00");
    }

    #[test]
    fn a_year_end_trade_stays_in_the_year_it_happened() {
        // 2026-12-31 23:30 JST is 14:30 UTC on the same day. Getting the zone
        // wrong the other way would push a 1 January trade back into 2026.
        let parsed = bitflyer().parse_timestamp("2026/12/31 23:30:00").unwrap();
        assert_eq!(parsed.to_rfc3339(), "2026-12-31T14:30:00+00:00");

        let new_year = bitflyer().parse_timestamp("2027/01/01 08:30:00").unwrap();
        assert_eq!(new_year.to_rfc3339(), "2026-12-31T23:30:00+00:00");
    }

    #[test]
    fn a_utc_export_is_left_alone() {
        let parsed = binance().parse_timestamp("2026-03-01 09:00:00").unwrap();
        assert_eq!(parsed.to_rfc3339(), "2026-03-01T09:00:00+00:00");
    }

    #[test]
    fn an_explicit_offset_in_the_value_beats_the_formats_zone() {
        // If the export bothered to say, it is authoritative.
        let parsed = bitflyer().parse_timestamp("2026-03-01T09:00:00Z").unwrap();
        assert_eq!(parsed.to_rfc3339(), "2026-03-01T09:00:00+00:00");
    }

    #[test]
    fn several_date_layouts_are_accepted() {
        // Exchanges change their export format between versions, and users
        // have files from both.
        for raw in ["2026/03/01 09:00:00", "2026-03-01 09:00:00"] {
            assert!(bitflyer().parse_timestamp(raw).is_ok(), "{raw}");
        }
    }

    #[test]
    fn a_date_with_no_time_is_read_as_midnight_local() {
        let parsed = generic().parse_timestamp("2026-03-01").unwrap();
        assert_eq!(parsed.to_rfc3339(), "2026-03-01T00:00:00+00:00");
    }

    #[test]
    fn an_unreadable_date_says_what_it_expected() {
        // A row that fails to import should tell the user what shape to fix.
        let error = generic().parse_timestamp("the third of March").unwrap_err();
        assert!(error.to_string().contains("%Y-%m-%d"), "{error}");
    }

    #[test]
    fn an_empty_timestamp_is_an_error_rather_than_the_epoch() {
        assert!(generic().parse_timestamp("   ").is_err());
    }

    #[test]
    fn a_venues_own_words_map_to_the_shared_vocabulary() {
        assert_eq!(bitflyer().parse_kind("買い"), Some(TxKind::Buy));
        assert_eq!(bitflyer().parse_kind("売り"), Some(TxKind::Sell));
        assert_eq!(coincheck().parse_kind("購入"), Some(TxKind::Buy));
        assert_eq!(
            binance().parse_kind("Staking Rewards"),
            Some(TxKind::Staking)
        );
    }

    #[test]
    fn kind_matching_ignores_case() {
        assert_eq!(binance().parse_kind("DEPOSIT"), Some(TxKind::Deposit));
        assert_eq!(binance().parse_kind("  deposit  "), Some(TxKind::Deposit));
    }

    #[test]
    fn a_venue_whose_table_is_incomplete_falls_back_to_the_shared_words() {
        // bitbank's table lists only buy and sell, but a row saying "airdrop"
        // should still read rather than being reported as unknown.
        assert_eq!(bitbank().parse_kind("airdrop"), Some(TxKind::Airdrop));
    }

    #[test]
    fn an_unrecognised_type_is_none_rather_than_a_guess() {
        // Quietly filing an unknown row as a trade would put a fabricated
        // disposal in someone's tax return.
        assert_eq!(binance().parse_kind("Some New Product Launch"), None);
    }

    #[test]
    fn every_built_in_format_has_a_zone_this_build_understands() {
        for format in built_in() {
            assert!(
                format.timezone.parse::<Tz>().is_ok(),
                "{} names an unknown zone: {}",
                format.id,
                format.timezone
            );
        }
    }

    #[test]
    fn every_built_in_format_has_a_unique_id() {
        let formats = built_in();
        let ids: std::collections::HashSet<_> = formats.iter().map(|f| &f.id).collect();
        assert_eq!(ids.len(), formats.len());
    }

    #[test]
    fn every_built_in_format_can_be_found_by_its_id() {
        for format in built_in() {
            assert_eq!(find(&format.id).map(|found| found.id), Some(format.id));
        }
        assert!(find("not-an-exchange").is_none());
    }

    #[test]
    fn the_japanese_venues_all_declare_tokyo_time() {
        // The ones where getting this wrong is most likely and most costly.
        for format in [bitflyer(), coincheck(), bitbank(), gmo_coin()] {
            assert_eq!(format.timezone, "Asia/Tokyo", "{}", format.id);
        }
    }
}
