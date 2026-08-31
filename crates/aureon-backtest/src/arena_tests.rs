//! Tests for the arena, kept beside it rather than inline: the fixtures are
//! long enough that they would bury the module they exercise.

use aureon_broker::ExecutionAssumptions;
use aureon_core::{AssetClass, Candle, InstrumentId};
use aureon_prediction::PredictionModelKey;
use chrono::{DateTime, Duration, TimeZone, Utc};
use rust_decimal::Decimal;

use crate::arena::{run, slice_period, ArenaResult, MIN_CANDLES};

fn start() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 5, 0, 0, 0).unwrap()
}

fn instrument() -> InstrumentId {
    InstrumentId {
        symbol: "TEST".to_string(),
        asset_class: AssetClass::Stock,
        exchange: Some("TSE".to_string()),
    }
}

/// Candles from a list of closes, one day apart.
fn candles(closes: &[f64]) -> Vec<Candle> {
    closes
        .iter()
        .enumerate()
        .map(|(index, close)| {
            let price = Decimal::try_from(*close).expect("a representable price");
            Candle {
                timestamp: start() + Duration::days(index as i64),
                open: price,
                high: price,
                low: price,
                close: price,
                volume: Decimal::from(1_000),
            }
        })
        .collect()
}

/// A rising tape long enough to produce decisions.
fn rising() -> Vec<Candle> {
    let closes: Vec<f64> = (0..60).map(|i| 100.0 + i as f64 * 1.5).collect();
    candles(&closes)
}

fn arena(candles: &[Candle]) -> ArenaResult {
    run(
        instrument(),
        candles,
        60,
        1_000_000.0,
        ExecutionAssumptions::default(),
    )
    .expect("the contest ran")
}

#[test]
fn every_contestant_starts_from_the_same_stake() {
    // The ranking only means something if the stake was equal. If this ever
    // drifts, the leaderboard is measuring the stake rather than the model.
    let result = arena(&rising());

    for entry in &result.entries {
        let opening = entry.equity_curve.first().expect("a starting point");
        assert_eq!(
            opening.equity, result.starting_capital,
            "{} did not start from the stake",
            entry.key
        );
    }
}

#[test]
fn the_curve_ends_where_the_reported_total_says_it_does() {
    // The bug this guards: equity moves by the trade return scaled by the
    // position fraction, and rebuilding a curve from returns alone assumes
    // full allocation. That produces a chart whose last point contradicts the
    // number printed beside it.
    let result = arena(&rising());

    for entry in result
        .entries
        .iter()
        .filter(|e| e.trades > 0 && !e.is_benchmark)
    {
        let last = entry.equity_curve.last().expect("an ending point");
        assert!(
            (last.equity - entry.final_equity).abs() < 1e-6,
            "{}: curve ends at {} but the total says {}",
            entry.key,
            last.equity,
            entry.final_equity
        );
    }
}

#[test]
fn holding_is_ranked_in_the_field_rather_than_beside_it() {
    // A leaderboard listing only the models implies one of them was worth
    // running. On a tape that only rises, holding is hard to beat, and it has
    // to be allowed to win.
    let result = arena(&rising());

    let benchmark = result
        .entries
        .iter()
        .find(|entry| entry.is_benchmark)
        .expect("holding is a contestant");
    assert!(benchmark.rank >= 1);
    // Derived rather than written down: adding a model should not break this
    // test, and forgetting to enter one in the arena should.
    assert_eq!(
        result.entries.len(),
        PredictionModelKey::all().len() + 1,
        "every model plus holding"
    );
}

#[test]
fn beating_holding_is_reported_as_its_own_answer() {
    let result = arena(&rising());

    let hold = result
        .entries
        .iter()
        .find(|entry| entry.is_benchmark)
        .expect("holding is a contestant")
        .final_equity;
    let best_model = result
        .entries
        .iter()
        .filter(|entry| !entry.is_benchmark)
        .map(|entry| entry.final_equity)
        .fold(f64::NEG_INFINITY, f64::max);

    assert_eq!(result.any_model_beat_holding, best_model > hold);
}

#[test]
fn the_field_is_ranked_by_what_it_finished_with() {
    let result = arena(&rising());

    for pair in result.entries.windows(2) {
        assert!(
            pair[0].final_equity >= pair[1].final_equity,
            "{} ({}) placed above {} ({})",
            pair[0].key,
            pair[0].final_equity,
            pair[1].key,
            pair[1].final_equity
        );
    }
    assert_eq!(result.entries[0].rank, 1);
    assert_eq!(result.winner().map(|e| e.rank), Some(1));
}

#[test]
fn contestants_that_finish_level_share_a_rank() {
    // Several models decline to trade on the same flat tape and all finish on
    // the stake. Separating them by float noise would invent an ordering the
    // numbers do not support.
    let flat = candles(&[100.0; 40]);
    let result = arena(&flat);

    let level: Vec<_> = result
        .entries
        .iter()
        .filter(|entry| (entry.final_equity - result.starting_capital).abs() < 1e-9)
        .collect();
    assert!(level.len() > 1, "expected a tie on a flat tape");

    let first_rank = level[0].rank;
    for entry in &level {
        assert_eq!(entry.rank, first_rank, "{} broke the tie", entry.key);
    }
}

#[test]
fn holding_reports_the_drawdown_it_actually_had() {
    // Reporting zero would flatter the one contestant that never trades.
    let mut closes: Vec<f64> = (0..30).map(|i| 100.0 + i as f64).collect();
    closes.extend((0..30).map(|i| 130.0 - i as f64 * 2.0));
    let result = arena(&candles(&closes));

    let benchmark = result
        .entries
        .iter()
        .find(|entry| entry.is_benchmark)
        .expect("holding is a contestant");
    assert!(
        benchmark.max_drawdown < -0.1,
        "a tape that halves should show a drawdown, got {}",
        benchmark.max_drawdown
    );
}

#[test]
fn a_period_too_short_to_decide_anything_is_refused() {
    // Rather than returning a field where every contestant finishes exactly
    // level -- a leaderboard that looks computed but says nothing.
    let short = candles(&[100.0; MIN_CANDLES - 1]);
    let error = run(
        instrument(),
        &short,
        60,
        1_000_000.0,
        ExecutionAssumptions::default(),
    )
    .expect_err("refused");
    assert!(error.contains("at least"), "{error}");
}

#[test]
fn a_stake_that_is_not_an_amount_is_refused() {
    let tape = rising();
    for stake in [0.0, -100.0, f64::NAN, f64::INFINITY] {
        assert!(
            run(
                instrument(),
                &tape,
                60,
                stake,
                ExecutionAssumptions::default()
            )
            .is_err(),
            "accepted a stake of {stake}"
        );
    }
}

#[test]
fn a_period_keeps_both_of_its_bounds() {
    let tape = candles(&[100.0; 10]);
    let from = tape[2].timestamp;
    let to = tape[7].timestamp;

    let sliced = slice_period(&tape, from, to);
    assert_eq!(sliced.len(), 6, "inclusive at both ends");
    assert_eq!(sliced.first().map(|c| c.timestamp), Some(from));
    assert_eq!(sliced.last().map(|c| c.timestamp), Some(to));
}

#[test]
fn the_contest_reports_the_period_it_actually_ran_over() {
    // Not the period that was asked for: if the tape is short, the reader
    // needs to see the dates the result covers.
    let tape = rising();
    let result = arena(&tape);

    assert_eq!(result.started_at, tape.first().unwrap().timestamp);
    assert_eq!(result.ended_at, tape.last().unwrap().timestamp);
    assert_eq!(result.candle_count, tape.len());
}
