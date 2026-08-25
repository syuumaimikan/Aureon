pub mod monte_carlo;
pub mod var;

use aureon_core::{candle_closes_to_f64, AiPrediction, Candle, SignalDirection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiskReport {
    pub volatility: f64,
    pub var_95: f64,
    pub cvar_95: f64,
    pub max_drawdown: f64,
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub risk_score: f64,
    pub allow_trade: bool,
    pub max_position_fraction: f64,
    pub reason: String,
}

pub struct RiskEngine;

impl RiskEngine {
    pub fn evaluate(candles: &[Candle], prediction: &AiPrediction) -> RiskReport {
        if candles.len() < 3 {
            return RiskReport {
                volatility: 0.0,
                var_95: 0.0,
                cvar_95: 0.0,
                max_drawdown: 0.0,
                sharpe_ratio: 0.0,
                sortino_ratio: 0.0,
                risk_score: 1.0,
                allow_trade: false,
                max_position_fraction: 0.0,
                reason: "insufficient candle history".to_string(),
            };
        }

        let closes = candle_closes_to_f64(candles);
        let returns: Vec<f64> = closes
            .windows(2)
            .map(|window| {
                let prev = window[0];
                let next = window[1];
                if prev.abs() < f64::EPSILON {
                    0.0
                } else {
                    (next - prev) / prev
                }
            })
            .collect();

        let mean = returns.iter().sum::<f64>() / returns.len() as f64;
        let volatility = (returns
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / returns.len() as f64)
            .sqrt();

        let mut sorted = returns.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let var_index = ((sorted.len() as f64) * 0.05).floor() as usize;
        let var_95 = sorted.get(var_index).copied().unwrap_or(0.0);
        let tail = &sorted[..=var_index.min(sorted.len().saturating_sub(1))];
        let cvar_95 = if tail.is_empty() {
            var_95
        } else {
            tail.iter().sum::<f64>() / tail.len() as f64
        };

        let mut peak = closes[0];
        let mut max_drawdown = 0.0;
        for price in closes {
            if price > peak {
                peak = price;
            }
            if peak.abs() > f64::EPSILON {
                let drawdown = (price - peak) / peak;
                if drawdown < max_drawdown {
                    max_drawdown = drawdown;
                }
            }
        }

        let sharpe_ratio = sample_sharpe(&returns);
        let sortino_ratio = sample_sortino(&returns);
        let risk_score =
            (volatility * 18.0 + max_drawdown.abs() * 4.0 + prediction.uncertainty_entropy)
                .clamp(0.0, 1.0);
        let confidence_penalty = (1.0 - prediction.confidence_score).max(0.0);
        let raw_size = 0.35 * (1.0 - risk_score) * (1.0 - confidence_penalty);
        let max_position_fraction = raw_size.clamp(0.0, 0.35);
        let allow_trade = prediction.is_tradeable
            && prediction.confidence_score >= 0.5
            && volatility < 0.05
            && max_drawdown.abs() < 0.2
            && !matches!(
                prediction.signal,
                SignalDirection::StrongSell | SignalDirection::Sell
            );

        let reason = if allow_trade {
            "risk gate passed".to_string()
        } else if volatility >= 0.05 {
            "volatility too high".to_string()
        } else if max_drawdown.abs() >= 0.2 {
            "drawdown too deep".to_string()
        } else if prediction.confidence_score < 0.5 {
            "confidence too low".to_string()
        } else {
            "signal rejected by risk gate".to_string()
        };

        RiskReport {
            volatility,
            var_95,
            cvar_95,
            max_drawdown,
            sharpe_ratio,
            sortino_ratio,
            risk_score,
            allow_trade,
            max_position_fraction,
            reason,
        }
    }
}

fn sample_sharpe(returns: &[f64]) -> f64 {
    if returns.len() < 2 {
        return 0.0;
    }
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    let std = (returns
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / (returns.len() - 1) as f64)
        .sqrt();
    if std.abs() < f64::EPSILON {
        0.0
    } else {
        (mean / std) * (returns.len() as f64).sqrt()
    }
}

fn sample_sortino(returns: &[f64]) -> f64 {
    if returns.len() < 2 {
        return 0.0;
    }
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    let downside: Vec<f64> = returns
        .iter()
        .copied()
        .filter(|value| *value < 0.0)
        .collect();
    if downside.is_empty() {
        return mean.max(0.0) * (returns.len() as f64).sqrt();
    }
    let downside_std =
        (downside.iter().map(|value| value.powi(2)).sum::<f64>() / downside.len() as f64).sqrt();
    if downside_std.abs() < f64::EPSILON {
        0.0
    } else {
        (mean / downside_std) * (returns.len() as f64).sqrt()
    }
}

pub fn risk_subsystem_ready() -> bool {
    true
}
