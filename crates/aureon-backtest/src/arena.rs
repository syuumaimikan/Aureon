//! A field of models trading the same tape, ranked by what they end with.
//!
//! # Why this is ranked differently from `compare_models`
//!
//! `compare_models` ranks by a composite score that folds in drawdown and
//! consistency, because that is the right way to choose a model to *use*. An
//! arena answers a narrower question -- who finished with the most money over
//! a fixed period -- and those two orderings genuinely disagree. A model that
//! takes one enormous winning position can top the arena while scoring badly,
//! and hiding that behind a risk-adjusted number would misreport who won.
//!
//! So the arena ranks on final equity, and carries the drawdown alongside it,
//! so a win bought with a 40% drawdown is visible as exactly that.
//!
//! # Buy-and-hold runs in the field, not beside it
//!
//! It is entered as a contestant rather than reported as a footnote. Most
//! strategies do not beat simply holding the instrument, and a leaderboard
//! that lists only the models implies one of them was worth running. If
//! holding wins, holding is shown in first place.

use aureon_broker::ExecutionAssumptions;
use aureon_core::{decimal_to_f64, Candle, InstrumentId};
use aureon_prediction::PredictionModelKey;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{buy_and_hold_return, BacktestEngine};

/// One point on a contestant's balance over the contest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EquityPoint {
    pub timestamp: DateTime<Utc>,
    pub equity: f64,
}

/// How one contestant finished.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArenaEntry {
    /// `buy-and-hold` for the benchmark, otherwise the model key.
    pub key: String,
    pub display_name: String,
    /// 1 is first place. Equal finishes share a rank.
    pub rank: usize,
    /// What the contestant ended with, in the same currency as the stake.
    pub final_equity: f64,
    /// Fraction, so 0.12 is a 12% gain on the stake.
    pub total_return: f64,
    /// Negative. Carried beside the ranking so a win bought with a deep
    /// drawdown is visible rather than implied to be skill.
    pub max_drawdown: f64,
    pub trades: usize,
    pub win_rate: f64,
    pub sharpe_ratio: f64,
    /// Whether this contestant is the buy-and-hold benchmark.
    pub is_benchmark: bool,
    pub equity_curve: Vec<EquityPoint>,
}

/// The finished contest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArenaResult {
    pub starting_capital: f64,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    pub candle_count: usize,
    pub horizon_minutes: u32,
    /// Ranked, best first. Includes the benchmark.
    pub entries: Vec<ArenaEntry>,
    /// Whether any model finished ahead of simply holding.
    ///
    /// Reported explicitly because it is the only question that decides
    /// whether running any of this was worth it, and a leaderboard read
    /// top-down does not answer it.
    pub any_model_beat_holding: bool,
}

impl ArenaResult {
    /// The winner, benchmark included.
    pub fn winner(&self) -> Option<&ArenaEntry> {
        self.entries.first()
    }
}

/// The smallest tape a contest can be run on.
///
/// The engine consumes seven candles per decision, so anything shorter
/// produces no decisions at all and a field of contestants that all finish
/// exactly level -- a leaderboard that looks computed but says nothing.
pub const MIN_CANDLES: usize = 8;

/// Keep only the candles inside a period.
///
/// Both bounds inclusive. Separate from `run` so a caller can see how much
/// tape a period actually has before committing to a contest.
pub fn slice_period(candles: &[Candle], from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Candle> {
    candles
        .iter()
        .filter(|candle| candle.timestamp >= from && candle.timestamp <= to)
        .cloned()
        .collect()
}

/// Run every model over the same tape, from the same stake.
///
/// Every contestant gets identical candles, an identical starting balance and
/// identical cost assumptions. That is what makes the ranking mean anything:
/// the only difference between two finishes is the decisions.
pub fn run(
    instrument: InstrumentId,
    candles: &[Candle],
    horizon_minutes: u32,
    starting_capital: f64,
    costs: ExecutionAssumptions,
) -> Result<ArenaResult, String> {
    if candles.len() < MIN_CANDLES {
        return Err(format!(
            "a contest needs at least {MIN_CANDLES} candles; this period has {}",
            candles.len()
        ));
    }
    if !(starting_capital.is_finite() && starting_capital > 0.0) {
        return Err("the starting balance must be a positive amount".to_string());
    }

    let started_at = candles
        .first()
        .map(|c| c.timestamp)
        .unwrap_or_else(Utc::now);
    let ended_at = candles.last().map(|c| c.timestamp).unwrap_or(started_at);

    let mut entries: Vec<ArenaEntry> = PredictionModelKey::all()
        .into_iter()
        .map(|model| {
            let result = BacktestEngine::run_with_model_and_costs(
                instrument.clone(),
                candles,
                horizon_minutes,
                model,
                costs,
            );

            // Every point comes from equity the engine recorded as it ran, so
            // the curve and the final figure cannot drift apart.
            let mut curve = vec![EquityPoint {
                timestamp: started_at,
                equity: starting_capital,
            }];
            curve.extend(result.trades.iter().map(|trade| EquityPoint {
                timestamp: trade.exit_timestamp,
                equity: trade.equity_after * starting_capital,
            }));

            ArenaEntry {
                key: model.as_str().to_string(),
                display_name: model.display_name().to_string(),
                rank: 0,
                final_equity: starting_capital * (1.0 + result.total_return),
                total_return: result.total_return,
                max_drawdown: result.max_drawdown,
                trades: result.trades.len(),
                win_rate: result.win_rate,
                sharpe_ratio: result.sharpe_ratio,
                is_benchmark: false,
                equity_curve: curve,
            }
        })
        .collect();

    entries.push(hold_entry(candles, starting_capital, started_at));

    // Final equity, as asked. Ties keep the order the field was built in,
    // which is stable across runs.
    entries.sort_by(|a, b| {
        b.final_equity
            .partial_cmp(&a.final_equity)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Equal finishes share a rank rather than being separated by float noise
    // that no reader could see in the numbers.
    let mut rank = 0usize;
    let mut previous: Option<f64> = None;
    for (index, entry) in entries.iter_mut().enumerate() {
        let tied = previous.is_some_and(|value: f64| (value - entry.final_equity).abs() < 1e-9);
        if !tied {
            rank = index + 1;
        }
        entry.rank = rank;
        previous = Some(entry.final_equity);
    }

    let hold_equity = entries
        .iter()
        .find(|entry| entry.is_benchmark)
        .map(|entry| entry.final_equity)
        .unwrap_or(starting_capital);
    let any_model_beat_holding = entries
        .iter()
        .any(|entry| !entry.is_benchmark && entry.final_equity > hold_equity);

    Ok(ArenaResult {
        starting_capital,
        started_at,
        ended_at,
        candle_count: candles.len(),
        horizon_minutes,
        entries,
        any_model_beat_holding,
    })
}

/// Buy on the first candle, sell on the last, do nothing in between.
fn hold_entry(candles: &[Candle], starting_capital: f64, started_at: DateTime<Utc>) -> ArenaEntry {
    let total_return = buy_and_hold_return(candles);

    // Marked to market on every candle: holding has a drawdown too, and
    // reporting it as zero would flatter the one contestant that never trades.
    let open = candles
        .first()
        .map(|c| decimal_to_f64(&c.close))
        .unwrap_or(0.0);
    let mut curve = vec![EquityPoint {
        timestamp: started_at,
        equity: starting_capital,
    }];
    let mut peak = starting_capital;
    let mut max_drawdown = 0.0f64;

    if open.abs() > f64::EPSILON {
        for candle in candles {
            let equity = starting_capital * (decimal_to_f64(&candle.close) / open);
            if equity > peak {
                peak = equity;
            }
            if peak.abs() > f64::EPSILON {
                max_drawdown = max_drawdown.min((equity - peak) / peak);
            }
            curve.push(EquityPoint {
                timestamp: candle.timestamp,
                equity,
            });
        }
    }

    ArenaEntry {
        key: "buy-and-hold".to_string(),
        display_name: "Buy and hold".to_string(),
        rank: 0,
        final_equity: starting_capital * (1.0 + total_return),
        total_return,
        max_drawdown,
        trades: if candles.is_empty() { 0 } else { 1 },
        // One position that either made money or did not.
        win_rate: if total_return > 0.0 { 1.0 } else { 0.0 },
        sharpe_ratio: 0.0,
        is_benchmark: true,
        equity_curve: curve,
    }
}
