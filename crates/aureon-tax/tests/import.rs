//! Reading real-shaped exchange exports.
//!
//! The CSVs here are written in the shape the venues actually produce —
//! Japanese column headers, JST timestamps with no offset, signed amount
//! columns — because those are the details that go wrong, and a test using
//! tidy English UTC data would not catch any of them.

use aureon_tax::import::{assets_used, detect_and_read, merge, read_csv};
use aureon_tax::{import, Asset, Method, PriceTable, TxKind};
use rust_decimal_macros::dec;
use std::collections::BTreeMap;

// -------------------------------------------------------------- bitFlyer

const BITFLYER: &str = "\
取引日時,取引種別,通貨1,通貨1数量,通貨2,通貨2数量,手数料,手数料通貨
2026/03/01 09:00:00,買い,BTC,0.5,JPY,4500000,675,JPY
2026/06/01 18:30:00,売り,BTC,-0.25,JPY,2750000,412,JPY
2026/06/15 12:00:00,入金,BTC,0.1,,,,
";

#[test]
fn a_japanese_export_reads_with_its_own_column_names() {
    let format = import::find("bitflyer").unwrap();
    let report = read_csv(BITFLYER, &format, None).unwrap();

    assert!(report.is_complete(), "{:?}", report.skipped);
    assert_eq!(report.imported(), 3);
    assert_eq!(report.transactions[0].kind, TxKind::Buy);
    assert_eq!(report.transactions[0].base_asset, Asset::new("BTC"));
    assert_eq!(report.transactions[0].base_amount, dec!(0.5));
}

#[test]
fn jst_timestamps_are_converted_rather_than_taken_as_utc() {
    // 09:00 JST is midnight UTC. Read as UTC, every row would land nine hours
    // late — and a 31 December trade would move into the next tax year.
    let format = import::find("bitflyer").unwrap();
    let report = read_csv(BITFLYER, &format, None).unwrap();

    assert_eq!(
        report.transactions[0].timestamp.to_rfc3339(),
        "2026-03-01T00:00:00+00:00"
    );
}

#[test]
fn a_negative_amount_in_a_signed_export_is_a_disposal() {
    // bitFlyer writes one signed quantity column. A "買い" row with a negative
    // amount is the asset leaving, whatever the label says.
    let format = import::find("bitflyer").unwrap();
    let report = read_csv(BITFLYER, &format, None).unwrap();

    let sale = &report.transactions[1];
    assert_eq!(sale.kind, TxKind::Sell);
    assert_eq!(
        sale.base_amount,
        dec!(0.25),
        "the amount is stored positive; direction comes from the kind"
    );
}

#[test]
fn a_fee_column_is_carried_through_with_its_currency() {
    let format = import::find("bitflyer").unwrap();
    let report = read_csv(BITFLYER, &format, None).unwrap();

    assert_eq!(report.transactions[0].fee_asset, Some(Asset::new("JPY")));
    assert_eq!(report.transactions[0].fee_amount, Some(dec!(675)));
}

#[test]
fn a_deposit_with_no_counterparty_still_imports() {
    // Movements have one side. Requiring both would drop every transfer.
    let format = import::find("bitflyer").unwrap();
    let report = read_csv(BITFLYER, &format, None).unwrap();

    let deposit = &report.transactions[2];
    assert_eq!(deposit.kind, TxKind::Deposit);
    assert_eq!(deposit.quote_asset, None);
}

// --------------------------------------------------------------- Binance

const BINANCE: &str = "\
UTC_Time,Operation,Coin,Change,Fee,Fee Coin
2026-03-01 09:00:00,Buy,ETH,10,0.01,ETH
2026-06-01 09:00:00,Staking Rewards,ETH,0.5,,
2026-09-01 09:00:00,Sell,ETH,-2,0.002,ETH
2026-09-02 09:00:00,Some New Product,XYZ,100,,
";

#[test]
fn a_utc_export_is_not_shifted() {
    let format = import::find("binance").unwrap();
    let report = read_csv(BINANCE, &format, None).unwrap();

    assert_eq!(
        report.transactions[0].timestamp.to_rfc3339(),
        "2026-03-01T09:00:00+00:00"
    );
}

#[test]
fn a_venues_own_wording_for_rewards_is_recognised() {
    let format = import::find("binance").unwrap();
    let report = read_csv(BINANCE, &format, None).unwrap();

    let reward = report
        .transactions
        .iter()
        .find(|item| item.kind == TxKind::Staking)
        .expect("Staking Rewards should map to staking");
    assert_eq!(reward.base_amount, dec!(0.5));
}

#[test]
fn an_unknown_transaction_type_is_reported_rather_than_guessed() {
    // Quietly filing an unrecognised row as a trade would put a fabricated
    // disposal in someone's tax return.
    let format = import::find("binance").unwrap();
    let report = read_csv(BINANCE, &format, None).unwrap();

    assert!(!report.is_complete());
    assert_eq!(report.unknown_kinds, vec!["Some New Product"]);
    assert_eq!(report.skipped.len(), 1);
    // The line number matches what a spreadsheet shows, so the user can find it.
    assert_eq!(report.skipped[0].line, 5);
}

#[test]
fn one_unreadable_row_does_not_lose_the_rest_of_the_file() {
    let format = import::find("binance").unwrap();
    let report = read_csv(BINANCE, &format, None).unwrap();
    assert_eq!(report.imported(), 3);
}

#[test]
fn the_same_kind_of_unknown_row_is_listed_once() {
    // A hundred rows of one unsupported type is one thing to fix, not a
    // hundred, and a review screen that says so is usable.
    let repeated = "\
UTC_Time,Operation,Coin,Change,Fee,Fee Coin
2026-03-01 09:00:00,Mystery Op,XYZ,1,,
2026-03-02 09:00:00,Mystery Op,XYZ,2,,
2026-03-03 09:00:00,Mystery Op,XYZ,3,,
";
    let format = import::find("binance").unwrap();
    let report = read_csv(repeated, &format, None).unwrap();

    assert_eq!(report.unknown_kinds.len(), 1);
    assert_eq!(report.skipped.len(), 3, "every row is still accounted for");
}

// --------------------------------------------------------------- generic

const GENERIC: &str = "\
timestamp,type,asset,amount,quote_asset,quote_amount,fee,fee_asset
2026-03-01T09:00:00,buy,BTC,1,JPY,9000000,13500,JPY
2026-06-01T09:00:00,trade,ETH,22,BTC,1,0.001,BTC
2026-09-01T09:00:00,sell,ETH,22,JPY,13200000,19800,JPY
";

#[test]
fn the_generic_format_reads_a_hand_written_file() {
    let report = read_csv(GENERIC, &import::generic(), None).unwrap();
    assert!(report.is_complete(), "{:?}", report.skipped);
    assert_eq!(report.imported(), 3);

    let swap = &report.transactions[1];
    assert_eq!(swap.kind, TxKind::Trade);
    assert_eq!(swap.base_asset, Asset::new("ETH"));
    assert_eq!(swap.quote_asset, Some(Asset::new("BTC")));
    assert_eq!(swap.quote_amount, Some(dec!(1)));
}

#[test]
fn an_imported_file_runs_straight_through_the_engine() {
    // The point of the whole import layer: a file in, a number out.
    let report = read_csv(GENERIC, &import::generic(), None).unwrap();

    let mut prices = PriceTable::new("test");
    let btc = Asset::new("BTC");
    let jpy = Asset::new("JPY");
    prices.insert(
        &btc,
        &jpy,
        chrono::DateTime::parse_from_rfc3339("2026-06-01T09:00:00Z")
            .unwrap()
            .into(),
        dec!(11000000),
    );

    let engine = aureon_tax::Engine::new(Method::MovingAverage, jpy, &prices);
    let result = engine.run(&report.transactions, &BTreeMap::new()).unwrap();

    // BTC: bought for 9,000,000 (plus 13,500 fee in the basis is not applied
    // to a buy), swapped away at 11,000,000 → 2,000,000 gain, less the
    // 0.001 BTC fee of 11,000 → 1,989,000.
    // ETH: acquired at 11,000,000, sold for 13,200,000 less 19,800 fee.
    assert!(result.unresolved.is_empty(), "{:?}", result.unresolved);
    assert_eq!(result.total_gain(), dec!(1989000) + dec!(2180200));
}

// -------------------------------------------------------------- detection

#[test]
fn a_file_is_matched_to_the_venue_that_wrote_it() {
    let (format, report) = detect_and_read(BITFLYER, None).unwrap();
    assert_eq!(format.id, "bitflyer");
    assert_eq!(format.timezone, "Asia/Tokyo");
    assert_eq!(report.imported(), 3);
}

#[test]
fn a_binance_file_is_not_mistaken_for_a_japanese_one() {
    // Guessing the wrong venue guesses the wrong time zone, which is the
    // expensive kind of wrong.
    let (format, _) = detect_and_read(BINANCE, None).unwrap();
    assert_eq!(format.id, "binance");
    assert_eq!(format.timezone, "UTC");
}

#[test]
fn an_unrecognised_header_falls_back_to_the_generic_format() {
    let (format, _) = detect_and_read(GENERIC, None).unwrap();
    assert_eq!(format.id, "generic");
}

#[test]
fn a_header_that_matches_nothing_does_not_pick_a_venue_at_random() {
    // Falls back to the generic format, which then fails on the missing
    // columns. A clear error beats silently adopting some venue's time zone.
    let nonsense = "a,b,c
1,2,3
";
    let error = detect_and_read(nonsense, None).unwrap_err();
    assert!(error.to_string().contains("timestamp"), "{error}");
}

// ---------------------------------------------------------------- merging

#[test]
fn importing_the_same_file_twice_does_not_double_the_year() {
    // People re-import after a failed upload, or to pick up new rows. Without
    // deduplication the reported gain would double.
    let first = read_csv(GENERIC, &import::generic(), None).unwrap();
    let second = read_csv(GENERIC, &import::generic(), None).unwrap();

    let merged = merge(&first.transactions, second.transactions);
    assert_eq!(merged.len(), first.transactions.len());
}

#[test]
fn a_re_import_with_new_rows_adds_only_the_new_ones() {
    let original = read_csv(GENERIC, &import::generic(), None).unwrap();

    let extended = format!("{GENERIC}2026-12-01T09:00:00,buy,BTC,0.1,JPY,1000000,1500,JPY\n");
    let updated = read_csv(&extended, &import::generic(), None).unwrap();

    let merged = merge(&original.transactions, updated.transactions);
    assert_eq!(merged.len(), original.transactions.len() + 1);
}

#[test]
fn merging_leaves_the_result_in_time_order() {
    // Imports arrive per exchange, so the combined list is rarely sorted.
    let japanese = read_csv(BITFLYER, &import::find("bitflyer").unwrap(), None).unwrap();
    let offshore = read_csv(BINANCE, &import::find("binance").unwrap(), None).unwrap();

    let merged = merge(&japanese.transactions, offshore.transactions);
    let mut previous = merged[0].timestamp;
    for transaction in &merged[1..] {
        assert!(transaction.timestamp >= previous);
        previous = transaction.timestamp;
    }
}

#[test]
fn two_venues_stay_distinguishable_after_a_merge() {
    let japanese = read_csv(BITFLYER, &import::find("bitflyer").unwrap(), None).unwrap();
    let offshore = read_csv(BINANCE, &import::find("binance").unwrap(), None).unwrap();

    let merged = merge(&japanese.transactions, offshore.transactions);
    let venues: std::collections::HashSet<&str> =
        merged.iter().map(|item| item.venue.id.as_str()).collect();
    assert!(venues.contains("bitflyer"));
    assert!(venues.contains("binance"));
}

#[test]
fn two_accounts_on_one_exchange_are_labelled_apart() {
    // Otherwise a per-exchange breakdown merges them into one line.
    let first = read_csv(
        BINANCE,
        &import::find("binance").unwrap(),
        Some("Binance (main)"),
    )
    .unwrap();
    let second = read_csv(
        BINANCE,
        &import::find("binance").unwrap(),
        Some("Binance (sub)"),
    )
    .unwrap();

    assert_eq!(first.transactions[0].venue.label, "Binance (main)");
    assert_eq!(second.transactions[0].venue.label, "Binance (sub)");
}

// ---------------------------------------------------------------- oddities

#[test]
fn thousands_separators_and_currency_symbols_are_read() {
    // Real exports carry all of these, and rejecting them would make a valid
    // file unreadable.
    let decorated = "\
timestamp,type,asset,amount,quote_asset,quote_amount,fee,fee_asset
2026-03-01T09:00:00,buy,BTC,1.5,JPY,\"13,500,000\",\"¥20,250\",JPY
";
    let report = read_csv(decorated, &import::generic(), None).unwrap();
    assert!(report.is_complete(), "{:?}", report.skipped);
    assert_eq!(report.transactions[0].quote_amount, Some(dec!(13500000)));
    assert_eq!(report.transactions[0].fee_amount, Some(dec!(20250)));
}

#[test]
fn an_accounting_style_negative_is_read_as_negative() {
    let parenthesised = "\
UTC_Time,Operation,Coin,Change,Fee,Fee Coin
2026-03-01 09:00:00,Buy,ETH,(2.5),,
";
    let format = import::find("binance").unwrap();
    let report = read_csv(parenthesised, &format, None).unwrap();

    // Negative in a signed export means the asset left.
    assert_eq!(report.transactions[0].kind, TxKind::Sell);
    assert_eq!(report.transactions[0].base_amount, dec!(2.5));
}

#[test]
fn blank_rows_are_padding_rather_than_errors() {
    let padded = "\
timestamp,type,asset,amount,quote_asset,quote_amount,fee,fee_asset
2026-03-01T09:00:00,buy,BTC,1,JPY,9000000,,

";
    let report = read_csv(padded, &import::generic(), None).unwrap();
    assert_eq!(report.imported(), 1);
    assert!(report.skipped.is_empty());
}

#[test]
fn a_zero_amount_row_is_dropped_rather_than_booked() {
    // Exchanges emit dust entries; each would otherwise become an empty
    // disposal in the report.
    let dust = "\
timestamp,type,asset,amount,quote_asset,quote_amount,fee,fee_asset
2026-03-01T09:00:00,sell,BTC,0,JPY,0,,
";
    let report = read_csv(dust, &import::generic(), None).unwrap();
    assert_eq!(report.imported(), 0);
    assert!(report.skipped.is_empty());
}

#[test]
fn a_file_with_no_recognisable_columns_says_what_it_wanted() {
    let wrong = "alpha,beta,gamma\n1,2,3\n";
    let error = read_csv(wrong, &import::generic(), None).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("timestamp"), "{message}");
    // And what it actually found, so the mismatch is visible.
    assert!(message.contains("alpha"), "{message}");
}

#[test]
fn a_trade_missing_its_other_side_is_flagged_with_its_line_number() {
    let incomplete = "\
timestamp,type,asset,amount,quote_asset,quote_amount,fee,fee_asset
2026-03-01T09:00:00,sell,BTC,1,,,,
";
    let report = read_csv(incomplete, &import::generic(), None).unwrap();
    assert_eq!(report.imported(), 0);
    assert_eq!(report.skipped[0].line, 2);
    assert!(report.skipped[0].reason.contains("paid or received"));
}

#[test]
fn the_assets_a_file_mentions_can_be_listed_before_running_it() {
    // So price coverage can be checked once, rather than failing row by row.
    let report = read_csv(GENERIC, &import::generic(), None).unwrap();
    let assets = assets_used(&report.transactions);

    assert!(assets.contains(&Asset::new("BTC")));
    assert!(assets.contains(&Asset::new("ETH")));
    assert!(assets.contains(&Asset::new("JPY")));
}

// ---------------------------------------------------------- ledger pairing

/// Binance's real shape: buying ETH with USDT is two rows sharing a timestamp.
const BINANCE_LEDGER: &str = "\
UTC_Time,Operation,Coin,Change,Fee,Fee Coin
2026-03-01 09:00:00,Transaction Buy,ETH,10,0.01,ETH
2026-03-01 09:00:00,Transaction Spend,USDT,-30000,,
2026-06-01 09:00:00,Staking Rewards,ETH,0.5,,
";

#[test]
fn the_two_halves_of_a_ledger_trade_are_rejoined() {
    // Neither row can be valued alone: `+10 ETH` says nothing about what was
    // paid. Together they are one trade with both sides.
    let format = import::find("binance").unwrap();
    let report = read_csv(BINANCE_LEDGER, &format, None).unwrap();

    let trade = report
        .transactions
        .iter()
        .find(|item| item.kind == TxKind::Trade)
        .expect("the pair should have become one trade");

    assert_eq!(trade.base_asset, Asset::new("ETH"));
    assert_eq!(trade.base_amount, dec!(10));
    assert_eq!(trade.quote_asset, Some(Asset::new("USDT")));
    assert_eq!(trade.quote_amount, Some(dec!(30000)));
    assert_eq!(trade.fee_asset, Some(Asset::new("ETH")));
}

#[test]
fn a_reward_in_a_ledger_export_is_not_swept_into_a_trade() {
    let format = import::find("binance").unwrap();
    let report = read_csv(BINANCE_LEDGER, &format, None).unwrap();

    let reward = report
        .transactions
        .iter()
        .find(|item| item.kind == TxKind::Staking)
        .expect("the reward stands alone");
    assert_eq!(reward.base_amount, dec!(0.5));
    assert!(reward.warnings.is_empty());
}

#[test]
fn an_unpaired_ledger_row_is_kept_and_flagged_rather_than_dropped() {
    // Valuing it at market is less exact than knowing what was paid, so the
    // row says so — but dropping it would quietly remove a disposal.
    let orphan = "\
UTC_Time,Operation,Coin,Change,Fee,Fee Coin
2026-03-01 09:00:00,Transaction Buy,ETH,10,,
";
    let format = import::find("binance").unwrap();
    let report = read_csv(orphan, &format, None).unwrap();

    assert_eq!(report.imported(), 1);
    assert!(
        !report.transactions[0].warnings.is_empty(),
        "an unpaired row should say its value came from a market price"
    );
}

#[test]
fn three_rows_at_one_timestamp_are_not_guessed_into_a_trade() {
    // Could be a three-way route or two unrelated fills. Inventing a pairing
    // would put a trade that did not happen into someone's return.
    let ambiguous = "\
UTC_Time,Operation,Coin,Change,Fee,Fee Coin
2026-03-01 09:00:00,Transaction Buy,ETH,10,,
2026-03-01 09:00:00,Transaction Buy,SOL,5,,
2026-03-01 09:00:00,Transaction Spend,USDT,-30000,,
";
    let format = import::find("binance").unwrap();
    let report = read_csv(ambiguous, &format, None).unwrap();

    assert!(
        !report
            .transactions
            .iter()
            .any(|item| item.kind == TxKind::Trade),
        "an ambiguous group must not be paired"
    );
    assert_eq!(report.imported(), 3, "every row is kept");
    assert!(report
        .transactions
        .iter()
        .all(|item| !item.warnings.is_empty()));
}

#[test]
fn two_fills_of_the_same_asset_are_not_paired_with_each_other() {
    // A buy and a sell of one asset in the same second is two fills, not a
    // trade of the asset for itself.
    let same_asset = "\
UTC_Time,Operation,Coin,Change,Fee,Fee Coin
2026-03-01 09:00:00,Transaction Buy,ETH,10,,
2026-03-01 09:00:00,Sell,ETH,-4,,
";
    let format = import::find("binance").unwrap();
    let report = read_csv(same_asset, &format, None).unwrap();

    assert!(!report
        .transactions
        .iter()
        .any(|item| item.kind == TxKind::Trade));
    assert_eq!(report.imported(), 2);
}

#[test]
fn a_paired_ledger_trade_runs_through_the_engine() {
    // The end-to-end point: a Binance export in, a realised gain out.
    let format = import::find("binance").unwrap();
    let report = read_csv(BINANCE_LEDGER, &format, None).unwrap();

    let mut prices = PriceTable::new("test");
    let usdt = Asset::new("USDT");
    let eth = Asset::new("ETH");
    let jpy = Asset::new("JPY");
    let march: chrono::DateTime<chrono::Utc> =
        chrono::DateTime::parse_from_rfc3339("2026-03-01T09:00:00Z")
            .unwrap()
            .into();
    let june: chrono::DateTime<chrono::Utc> =
        chrono::DateTime::parse_from_rfc3339("2026-06-01T09:00:00Z")
            .unwrap()
            .into();

    prices.insert(&usdt, &jpy, march, dec!(150));
    prices.insert(&eth, &jpy, march, dec!(450000));
    prices.insert(&eth, &jpy, june, dec!(500000));

    let engine = aureon_tax::Engine::new(Method::MovingAverage, jpy, &prices);
    let result = engine.run(&report.transactions, &BTreeMap::new()).unwrap();

    assert!(result.unresolved.is_empty(), "{:?}", result.unresolved);

    // The USDT spent is a disposal at 30,000 × 150 = 4,500,000, against a zero
    // basis because no purchase of it was imported.
    assert_eq!(result.realized.len(), 1);
    assert_eq!(result.realized[0].asset, Asset::new("USDT"));

    // The ETH is acquired at what the USDT was worth, less the fee.
    assert_eq!(result.holdings["ETH"].quantity, dec!(10.5));
    // Plus the staking reward at 0.5 × 500,000.
    assert_eq!(result.total_income(), dec!(250000));
}
