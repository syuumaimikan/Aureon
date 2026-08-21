use aureon_core::{candle_closes_to_f64, Candle};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegimeLabel {
    Bull,
    Bear,
    Range,
    HighVolatility,
    Panic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegimeAssessment {
    pub label: RegimeLabel,
    pub trend_score: f64,
    pub volatility_score: f64,
    pub confidence: f64,
}

pub struct RegimeDetector;

impl RegimeDetector {
    pub fn detect(candles: &[Candle]) -> RegimeAssessment {
        if candles.len() < 3 {
            return RegimeAssessment {
                label: RegimeLabel::Range,
                trend_score: 0.0,
                volatility_score: 0.0,
                confidence: 0.1,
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

        let mean_return = returns.iter().sum::<f64>() / returns.len() as f64;
        let variance = returns
            .iter()
            .map(|value| (value - mean_return).powi(2))
            .sum::<f64>()
            / returns.len() as f64;
        let volatility = variance.sqrt();
        let cumulative_return = if closes.first().copied().unwrap_or_default().abs() < f64::EPSILON
        {
            0.0
        } else {
            (closes.last().copied().unwrap_or_default()
                - closes.first().copied().unwrap_or_default())
                / closes.first().copied().unwrap_or(1.0)
        };

        let (label, confidence) = if cumulative_return < -0.03 && volatility > 0.02 {
            (RegimeLabel::Panic, 0.9)
        } else if volatility > 0.025 {
            (RegimeLabel::HighVolatility, 0.8)
        } else if cumulative_return > 0.01 {
            (RegimeLabel::Bull, 0.75)
        } else if cumulative_return < -0.01 {
            (RegimeLabel::Bear, 0.75)
        } else {
            (RegimeLabel::Range, 0.6)
        };

        RegimeAssessment {
            label,
            trend_score: cumulative_return,
            volatility_score: volatility,
            confidence,
        }
    }
}

pub fn regime_subsystem_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use aureon_core::Candle;
    use chrono::{Duration, Utc};
    use rust_decimal::Decimal;

    use super::{RegimeDetector, RegimeLabel};

    #[test]
    fn detects_bull_regime() {
        let now = Utc::now();
        let candles = (0..6)
            .map(|index| Candle {
                timestamp: now + Duration::minutes(index),
                open: Decimal::new(100 + index as i64, 0),
                high: Decimal::new(101 + index as i64, 0),
                low: Decimal::new(99 + index as i64, 0),
                close: Decimal::new(100 + index as i64 * 2, 0),
                volume: Decimal::new(1_000, 0),
            })
            .collect::<Vec<_>>();

        let regime = RegimeDetector::detect(&candles);
        assert_eq!(regime.label, RegimeLabel::Bull);
    }
}
