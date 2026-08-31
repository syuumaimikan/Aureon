pub mod arena;

#[cfg(test)]
mod arena_tests;

use aureon_broker::{round_trip_cost_fraction, ExecutionAssumptions};
use aureon_core::{decimal_to_f64, Candle, InstrumentId, SignalDirection};
use aureon_portfolio::{PortfolioEngine, SignalDecision, SuggestedAction};
use aureon_prediction::PredictionModelKey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestTrade {
    pub entry_timestamp: chrono::DateTime<chrono::Utc>,
    pub exit_timestamp: chrono::DateTime<chrono::Utc>,
    pub entry_price: f64,
    pub exit_price: f64,
    pub return_pct: f64,
    /// Equity after this trade, on a book that started at 1.0.
    ///
    /// Recorded here rather than derived later. `return_pct` is the return on
    /// the *instrument*; equity moves by that scaled by how much of the book
    /// the position took, and that fraction is not otherwise kept. Rebuilding
    /// a curve from `return_pct` alone silently assumes full allocation and
    /// produces a final figure that disagrees with `total_return`.
    #[serde(default)]
    pub equity_after: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestResult {
    pub decisions: usize,
    pub trades: Vec<BacktestTrade>,
    pub total_return: f64,
    pub win_rate: f64,
    pub max_drawdown: f64,
    pub directional_accuracy: f64,
    pub signal_coverage: f64,
    pub average_trade_return: f64,
    pub profit_factor: f64,
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub fee_bps: f64,
    pub slippage_bps: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestModelResult {
    pub model_key: String,
    pub display_name: String,
    pub result: BacktestResult,
    pub benchmark_return: f64,
    pub excess_return: f64,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestModelComparison {
    pub winner_model_key: String,
    pub winner_score: f64,
    pub models: Vec<BacktestModelResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WalkForwardWindowResult {
    pub window_index: usize,
    pub start_timestamp: chrono::DateTime<chrono::Utc>,
    pub end_timestamp: chrono::DateTime<chrono::Utc>,
    pub candle_count: usize,
    pub winner_model_key: String,
    pub winner_score: f64,
    pub benchmark_return: f64,
    pub models: Vec<BacktestModelResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WalkForwardModelAggregate {
    pub model_key: String,
    pub display_name: String,
    pub windows: usize,
    pub wins: usize,
    pub win_rate: f64,
    pub average_score: f64,
    pub average_total_return: f64,
    pub average_excess_return: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WalkForwardEvaluationResult {
    pub total_windows: usize,
    pub lookback_candles: usize,
    pub step_candles: usize,
    pub winner_model_key: String,
    pub winner_win_rate: f64,
    pub windows: Vec<WalkForwardWindowResult>,
    pub aggregates: Vec<WalkForwardModelAggregate>,
}

pub struct BacktestEngine;

impl BacktestEngine {
    pub fn run(
        instrument: InstrumentId,
        candles: &[Candle],
        horizon_minutes: u32,
    ) -> BacktestResult {
        Self::run_with_model_and_costs(
            instrument,
            candles,
            horizon_minutes,
            PredictionModelKey::Ensemble,
            ExecutionAssumptions::default(),
        )
    }

    pub fn run_with_model(
        instrument: InstrumentId,
        candles: &[Candle],
        horizon_minutes: u32,
        model_key: PredictionModelKey,
    ) -> BacktestResult {
        Self::run_with_model_and_costs(
            instrument,
            candles,
            horizon_minutes,
            model_key,
            ExecutionAssumptions::default(),
        )
    }

    pub fn run_with_model_and_costs(
        instrument: InstrumentId,
        candles: &[Candle],
        horizon_minutes: u32,
        model_key: PredictionModelKey,
        costs: ExecutionAssumptions,
    ) -> BacktestResult {
        let mut trades = Vec::new();
        let mut equity = 1.0;
        let mut peak = 1.0;
        let mut max_drawdown = 0.0;
        let mut wins = 0usize;
        let mut decisions = 0usize;
        let mut directional_predictions = 0usize;
        let mut directional_hits = 0usize;
        let mut actionable_signals = 0usize;
        let mut gross_profit = 0.0f64;
        let mut gross_loss = 0.0f64;
        let mut equity_returns = Vec::new();
        let round_trip_cost = round_trip_cost_fraction(costs);

        for window in candles.windows(7) {
            decisions += 1;
            let history = window[..6].to_vec();
            let latest = &window[6];
            let decision: SignalDecision = PortfolioEngine::analyze_with_model(
                instrument.clone(),
                history.clone(),
                horizon_minutes,
                model_key,
            )
            .decision;

            let entry = history
                .last()
                .map(|c| decimal_to_f64(&c.close))
                .unwrap_or(0.0);
            let exit = decimal_to_f64(&latest.close);
            let realized_return = if entry.abs() < f64::EPSILON {
                0.0
            } else {
                (exit - entry) / entry
            };

            let predicted_direction = match decision.prediction.signal {
                SignalDirection::StrongBuy | SignalDirection::Buy => 1,
                SignalDirection::StrongSell | SignalDirection::Sell => -1,
                _ => 0,
            };
            let realized_direction = if realized_return > 0.0 {
                1
            } else if realized_return < 0.0 {
                -1
            } else {
                0
            };

            if predicted_direction != 0 {
                directional_predictions += 1;
                if predicted_direction == realized_direction {
                    directional_hits += 1;
                }
            }

            if decision.prediction.is_tradeable {
                actionable_signals += 1;
            }

            if matches!(
                decision.allocation.suggested_action,
                SuggestedAction::EnterLong
            ) {
                let net_return = realized_return - round_trip_cost;
                let previous_equity = equity;
                equity *= 1.0 + net_return * decision.allocation.target_position_fraction;
                equity_returns.push(if previous_equity.abs() < f64::EPSILON {
                    0.0
                } else {
                    (equity - previous_equity) / previous_equity
                });
                if net_return > 0.0 {
                    wins += 1;
                    gross_profit += net_return;
                } else if net_return < 0.0 {
                    gross_loss += net_return.abs();
                }
                if equity > peak {
                    peak = equity;
                }
                let drawdown = (equity - peak) / peak;
                if drawdown < max_drawdown {
                    max_drawdown = drawdown;
                }
                trades.push(BacktestTrade {
                    entry_timestamp: history
                        .last()
                        .map(|c| c.timestamp)
                        .unwrap_or(latest.timestamp),
                    exit_timestamp: latest.timestamp,
                    entry_price: entry,
                    exit_price: exit,
                    return_pct: net_return,
                    equity_after: equity,
                });
            }
        }

        let total_return = equity - 1.0;
        let win_rate = if trades.is_empty() {
            0.0
        } else {
            wins as f64 / trades.len() as f64
        };
        let directional_accuracy = if directional_predictions == 0 {
            0.0
        } else {
            directional_hits as f64 / directional_predictions as f64
        };
        let signal_coverage = if decisions == 0 {
            0.0
        } else {
            actionable_signals as f64 / decisions as f64
        };
        let average_trade_return = if trades.is_empty() {
            0.0
        } else {
            trades.iter().map(|trade| trade.return_pct).sum::<f64>() / trades.len() as f64
        };
        let profit_factor = if gross_loss <= f64::EPSILON {
            if gross_profit > 0.0 {
                gross_profit
            } else {
                0.0
            }
        } else {
            gross_profit / gross_loss
        };
        let sharpe_ratio = ratio_from_returns(&equity_returns, false);
        let sortino_ratio = ratio_from_returns(&equity_returns, true);

        BacktestResult {
            decisions,
            trades,
            total_return,
            win_rate,
            max_drawdown,
            directional_accuracy,
            signal_coverage,
            average_trade_return,
            profit_factor,
            sharpe_ratio,
            sortino_ratio,
            fee_bps: costs.fee_bps,
            slippage_bps: costs.slippage_bps,
        }
    }

    pub fn compare_models(
        instrument: InstrumentId,
        candles: &[Candle],
        horizon_minutes: u32,
    ) -> BacktestModelComparison {
        let benchmark_return = buy_and_hold_return(candles);
        let mut models = PredictionModelKey::all()
            .into_iter()
            .map(|model_key| {
                let result =
                    Self::run_with_model(instrument.clone(), candles, horizon_minutes, model_key);
                let score = composite_score(&result, benchmark_return);
                BacktestModelResult {
                    model_key: model_key.to_string(),
                    display_name: model_key.display_name().to_string(),
                    excess_return: result.total_return - benchmark_return,
                    benchmark_return,
                    score,
                    result,
                }
            })
            .collect::<Vec<_>>();

        models.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let winner = models.first().cloned().unwrap_or(BacktestModelResult {
            model_key: PredictionModelKey::Ensemble.to_string(),
            display_name: PredictionModelKey::Ensemble.display_name().to_string(),
            result: empty_backtest_result(),
            benchmark_return,
            excess_return: 0.0,
            score: 0.0,
        });

        BacktestModelComparison {
            winner_model_key: winner.model_key,
            winner_score: winner.score,
            models,
        }
    }

    pub fn walk_forward_compare_models(
        instrument: InstrumentId,
        candles: &[Candle],
        horizon_minutes: u32,
        lookback_candles: usize,
        step_candles: usize,
    ) -> WalkForwardEvaluationResult {
        let normalized_lookback = lookback_candles.max(16);
        let normalized_step = step_candles.max(4);
        let mut windows = Vec::new();

        if candles.len() < normalized_lookback {
            return WalkForwardEvaluationResult {
                total_windows: 0,
                lookback_candles: normalized_lookback,
                step_candles: normalized_step,
                winner_model_key: PredictionModelKey::Ensemble.to_string(),
                winner_win_rate: 0.0,
                windows,
                aggregates: Vec::new(),
            };
        }

        let mut end = normalized_lookback;
        let mut window_index = 0usize;
        while end <= candles.len() {
            let start = end.saturating_sub(normalized_lookback);
            let slice = &candles[start..end];
            let comparison = Self::compare_models(instrument.clone(), slice, horizon_minutes);
            let benchmark_return = buy_and_hold_return(slice);
            let start_timestamp = slice
                .first()
                .map(|c| c.timestamp)
                .unwrap_or_else(chrono::Utc::now);
            let end_timestamp = slice.last().map(|c| c.timestamp).unwrap_or(start_timestamp);

            windows.push(WalkForwardWindowResult {
                window_index,
                start_timestamp,
                end_timestamp,
                candle_count: slice.len(),
                winner_model_key: comparison.winner_model_key.clone(),
                winner_score: comparison.winner_score,
                benchmark_return,
                models: comparison.models,
            });

            end = end.saturating_add(normalized_step);
            window_index += 1;
        }

        let mut aggregates = PredictionModelKey::all()
            .into_iter()
            .map(|model_key| {
                let model_results = windows
                    .iter()
                    .filter_map(|window| {
                        window
                            .models
                            .iter()
                            .find(|model| model.model_key == model_key.to_string())
                    })
                    .collect::<Vec<_>>();
                let wins = windows
                    .iter()
                    .filter(|window| window.winner_model_key == model_key.to_string())
                    .count();
                let windows_count = model_results.len();
                let average_score = if windows_count == 0 {
                    0.0
                } else {
                    model_results.iter().map(|item| item.score).sum::<f64>() / windows_count as f64
                };
                let average_total_return = if windows_count == 0 {
                    0.0
                } else {
                    model_results
                        .iter()
                        .map(|item| item.result.total_return)
                        .sum::<f64>()
                        / windows_count as f64
                };
                let average_excess_return = if windows_count == 0 {
                    0.0
                } else {
                    model_results
                        .iter()
                        .map(|item| item.excess_return)
                        .sum::<f64>()
                        / windows_count as f64
                };

                WalkForwardModelAggregate {
                    model_key: model_key.to_string(),
                    display_name: model_key.display_name().to_string(),
                    windows: windows_count,
                    wins,
                    win_rate: if windows.is_empty() {
                        0.0
                    } else {
                        wins as f64 / windows.len() as f64
                    },
                    average_score,
                    average_total_return,
                    average_excess_return,
                }
            })
            .collect::<Vec<_>>();

        aggregates.sort_by(|left, right| {
            right
                .win_rate
                .partial_cmp(&left.win_rate)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    right
                        .average_score
                        .partial_cmp(&left.average_score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });

        let winner = aggregates
            .first()
            .cloned()
            .unwrap_or(WalkForwardModelAggregate {
                model_key: PredictionModelKey::Ensemble.to_string(),
                display_name: PredictionModelKey::Ensemble.display_name().to_string(),
                windows: 0,
                wins: 0,
                win_rate: 0.0,
                average_score: 0.0,
                average_total_return: 0.0,
                average_excess_return: 0.0,
            });

        WalkForwardEvaluationResult {
            total_windows: windows.len(),
            lookback_candles: normalized_lookback,
            step_candles: normalized_step,
            winner_model_key: winner.model_key,
            winner_win_rate: winner.win_rate,
            windows,
            aggregates,
        }
    }
}

pub fn buy_and_hold_return(candles: &[Candle]) -> f64 {
    let Some(first) = candles.first() else {
        return 0.0;
    };
    let Some(last) = candles.last() else {
        return 0.0;
    };
    let entry = decimal_to_f64(&first.close);
    let exit = decimal_to_f64(&last.close);
    if entry.abs() < f64::EPSILON {
        0.0
    } else {
        (exit - entry) / entry
    }
}

pub fn composite_score(result: &BacktestResult, benchmark_return: f64) -> f64 {
    let profit_factor_component = (result.profit_factor / 4.0).clamp(0.0, 1.0);
    let drawdown_penalty = result.max_drawdown.abs().clamp(0.0, 0.5);
    let excess_return = result.total_return - benchmark_return;
    let sharpe_component = (result.sharpe_ratio / 4.0).clamp(-0.5, 1.0);

    result.total_return * 0.30
        + excess_return * 0.18
        + result.directional_accuracy * 0.18
        + result.signal_coverage * 0.08
        + result.win_rate * 0.05
        + profit_factor_component * 0.08
        + sharpe_component * 0.13
        - drawdown_penalty * 0.12
}

fn empty_backtest_result() -> BacktestResult {
    let costs = ExecutionAssumptions::default();
    BacktestResult {
        decisions: 0,
        trades: Vec::new(),
        total_return: 0.0,
        win_rate: 0.0,
        max_drawdown: 0.0,
        directional_accuracy: 0.0,
        signal_coverage: 0.0,
        average_trade_return: 0.0,
        profit_factor: 0.0,
        sharpe_ratio: 0.0,
        sortino_ratio: 0.0,
        fee_bps: costs.fee_bps,
        slippage_bps: costs.slippage_bps,
    }
}

fn ratio_from_returns(returns: &[f64], sortino: bool) -> f64 {
    if returns.len() < 2 {
        return 0.0;
    }
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    let variance_source: Vec<f64> = if sortino {
        returns
            .iter()
            .copied()
            .filter(|value| *value < 0.0)
            .collect()
    } else {
        returns.to_vec()
    };
    if variance_source.is_empty() {
        return mean.max(0.0) * (returns.len() as f64).sqrt();
    }
    let std = (variance_source
        .iter()
        .map(|value| value.powi(2))
        .sum::<f64>()
        / variance_source.len() as f64)
        .sqrt();
    if std.abs() < f64::EPSILON {
        0.0
    } else {
        (mean / std) * (returns.len() as f64).sqrt()
    }
}

pub fn backtest_subsystem_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::BacktestEngine;
    use aureon_core::{AssetClass, Candle, InstrumentId};
    use aureon_prediction::PredictionModelKey;
    use chrono::{Duration, Utc};
    use rust_decimal::Decimal;

    fn sample_candles() -> Vec<Candle> {
        let now = Utc::now();
        (0..24)
            .map(|index| Candle {
                timestamp: now + Duration::minutes(index),
                open: Decimal::new(100 + index, 0),
                high: Decimal::new(101 + index, 0),
                low: Decimal::new(99 + index, 0),
                close: Decimal::new(100 + index * 2, 0),
                volume: Decimal::new(1_000 + index, 0),
            })
            .collect::<Vec<_>>()
    }

    #[test]
    fn produces_backtest_result_from_trending_series() {
        let candles = sample_candles();
        let result = BacktestEngine::run(
            InstrumentId::new("BTCUSD", AssetClass::Crypto),
            &candles,
            60,
        );

        assert!(result.decisions > 0);
    }

    #[test]
    fn compares_multiple_models() {
        let candles = sample_candles();
        let comparison = BacktestEngine::compare_models(
            InstrumentId::new("BTCUSD", AssetClass::Crypto),
            &candles,
            60,
        );

        // Every model the prediction crate offers, the ensemble included —
        // it is backtested alongside its own members so a reader can see
        // whether blending them actually helped. Derived rather than written
        // down, so adding a model cannot silently skip it here.
        assert_eq!(comparison.models.len(), PredictionModelKey::all().len());
    }
}
