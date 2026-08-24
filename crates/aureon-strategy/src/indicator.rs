//! Indicators a rule can compare against.
//!
//! Every indicator is a pure function of the candles up to and including the
//! bar being evaluated. That is not a style preference: a strategy engine that
//! could read a future bar would produce backtest results no live run could
//! reproduce, which is the single most common way an automated trading system
//! lies to its author.

use aureon_core::{decimal_to_f64, Candle};
use serde::{Deserialize, Serialize};

/// A value a condition can compare.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Indicator {
    /// The close of the bar being evaluated.
    Close,
    /// Simple moving average.
    Sma { period: usize },
    /// Exponential moving average.
    Ema { period: usize },
    /// Highest high over a lookback.
    HighestHigh { period: usize },
    /// Lowest low over a lookback.
    LowestLow { period: usize },
    /// Relative Strength Index, 0–100.
    Rsi { period: usize },
    /// Standard deviation of returns over a lookback, as a fraction.
    Volatility { period: usize },
    /// A fixed number, so a rule can compare against a price level.
    Constant { value: f64 },
    /// Another indicator scaled by a factor — `Sma(20) * 1.02` is a 2% band.
    Scaled {
        of: Box<Indicator>,
        factor: f64,
    },
}

impl Indicator {
    /// Compute the indicator at the last bar of `candles`.
    ///
    /// Returns `None` when there is not enough history. A rule comparing an
    /// unavailable indicator does not fire — it must never silently be treated
    /// as zero, which would make a "price below the 200-day average" rule
    /// trigger on a brand new listing.
    pub fn value(&self, candles: &[Candle]) -> Option<f64> {
        if candles.is_empty() {
            return None;
        }

        match self {
            Self::Close => candles.last().map(|candle| decimal_to_f64(&candle.close)),

            Self::Constant { value } => Some(*value),

            Self::Scaled { of, factor } => of.value(candles).map(|value| value * factor),

            Self::Sma { period } => {
                let period = (*period).max(1);
                if candles.len() < period {
                    return None;
                }
                let closes = closes(candles);
                Some(closes[closes.len() - period..].iter().sum::<f64>() / period as f64)
            }

            Self::Ema { period } => {
                let period = (*period).max(1);
                if candles.len() < period {
                    return None;
                }
                let closes = closes(candles);
                // Seed with the SMA of the first `period` bars, the standard
                // convention, so two implementations agree on the same series.
                let mut ema = closes[..period].iter().sum::<f64>() / period as f64;
                let multiplier = 2.0 / (period as f64 + 1.0);
                for close in &closes[period..] {
                    ema = (close - ema) * multiplier + ema;
                }
                Some(ema)
            }

            Self::HighestHigh { period } => {
                let period = (*period).max(1);
                if candles.len() < period {
                    return None;
                }
                candles[candles.len() - period..]
                    .iter()
                    .map(|candle| decimal_to_f64(&candle.high))
                    .fold(None, |best: Option<f64>, value| {
                        Some(best.map_or(value, |best| best.max(value)))
                    })
            }

            Self::LowestLow { period } => {
                let period = (*period).max(1);
                if candles.len() < period {
                    return None;
                }
                candles[candles.len() - period..]
                    .iter()
                    .map(|candle| decimal_to_f64(&candle.low))
                    .fold(None, |best: Option<f64>, value| {
                        Some(best.map_or(value, |best| best.min(value)))
                    })
            }

            Self::Rsi { period } => {
                let period = (*period).max(1);
                if candles.len() < period + 1 {
                    return None;
                }
                Some(rsi(&closes(candles), period))
            }

            Self::Volatility { period } => {
                let period = (*period).max(2);
                if candles.len() < period + 1 {
                    return None;
                }
                let closes = closes(candles);
                let returns: Vec<f64> = closes[closes.len() - period - 1..]
                    .windows(2)
                    .map(|pair| {
                        if pair[0].abs() < f64::EPSILON {
                            0.0
                        } else {
                            (pair[1] - pair[0]) / pair[0]
                        }
                    })
                    .collect();
                let mean = returns.iter().sum::<f64>() / returns.len() as f64;
                Some(
                    (returns
                        .iter()
                        .map(|value| (value - mean).powi(2))
                        .sum::<f64>()
                        / returns.len() as f64)
                        .sqrt(),
                )
            }
        }
    }

    /// Bars of history this indicator needs before it produces a value.
    pub fn required_history(&self) -> usize {
        match self {
            Self::Close | Self::Constant { .. } => 1,
            Self::Scaled { of, .. } => of.required_history(),
            Self::Sma { period } | Self::Ema { period } => (*period).max(1),
            Self::HighestHigh { period } | Self::LowestLow { period } => (*period).max(1),
            Self::Rsi { period } => (*period).max(1) + 1,
            Self::Volatility { period } => (*period).max(2) + 1,
        }
    }

    /// A label for the explanation shown next to a fired rule.
    pub fn label(&self) -> String {
        match self {
            Self::Close => "close".to_string(),
            Self::Sma { period } => format!("SMA({period})"),
            Self::Ema { period } => format!("EMA({period})"),
            Self::HighestHigh { period } => format!("highest high ({period})"),
            Self::LowestLow { period } => format!("lowest low ({period})"),
            Self::Rsi { period } => format!("RSI({period})"),
            Self::Volatility { period } => format!("volatility({period})"),
            Self::Constant { value } => format!("{value}"),
            Self::Scaled { of, factor } => format!("{} x {factor}", of.label()),
        }
    }
}

fn closes(candles: &[Candle]) -> Vec<f64> {
    candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.close))
        .collect()
}

/// Wilder-style RSI over the final `period` changes.
fn rsi(closes: &[f64], period: usize) -> f64 {
    let start = closes.len().saturating_sub(period + 1);
    let window = &closes[start..];

    let mut gains = 0.0;
    let mut losses = 0.0;
    for pair in window.windows(2) {
        let change = pair[1] - pair[0];
        if change > 0.0 {
            gains += change;
        } else {
            losses -= change;
        }
    }

    if losses <= f64::EPSILON {
        return if gains > 0.0 { 100.0 } else { 50.0 };
    }

    let relative_strength = gains / losses;
    100.0 - 100.0 / (1.0 + relative_strength)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use rust_decimal::Decimal;

    fn candles(prices: &[f64]) -> Vec<Candle> {
        let now = Utc::now();
        prices
            .iter()
            .enumerate()
            .map(|(index, price)| {
                let decimal = |value: f64| {
                    Decimal::from_str_exact(&format!("{value:.6}")).expect("valid decimal")
                };
                Candle {
                    timestamp: now + Duration::minutes(index as i64),
                    open: decimal(*price),
                    high: decimal(price * 1.01),
                    low: decimal(price * 0.99),
                    close: decimal(*price),
                    volume: Decimal::new(1_000, 0),
                }
            })
            .collect()
    }

    #[test]
    fn close_reads_the_final_bar() {
        let series = candles(&[10.0, 20.0, 30.0]);
        assert_eq!(Indicator::Close.value(&series), Some(30.0));
    }

    #[test]
    fn sma_averages_the_lookback() {
        let series = candles(&[10.0, 20.0, 30.0, 40.0]);
        let value = Indicator::Sma { period: 3 }.value(&series).unwrap();
        assert!((value - 30.0).abs() < 1e-9, "got {value}");
    }

    #[test]
    fn ema_reacts_faster_than_sma_to_a_recent_move() {
        // On a constant-slope ramp the two converge to the same value, so the
        // difference only shows after a *change*: flat, then a sharp rise.
        let mut prices = vec![100.0; 30];
        prices.extend([104.0, 108.0, 112.0, 116.0, 120.0]);
        let series = candles(&prices);

        let sma = Indicator::Sma { period: 10 }.value(&series).unwrap();
        let ema = Indicator::Ema { period: 10 }.value(&series).unwrap();
        assert!(
            ema > sma,
            "ema {ema} should lead sma {sma} after a fresh rally"
        );
    }

    #[test]
    fn ema_and_sma_agree_on_a_steady_ramp() {
        // A constant slope is the case where they coincide; asserting it keeps
        // the seeding convention honest.
        let series = candles(&(1..=200).map(|i| i as f64).collect::<Vec<_>>());
        let sma = Indicator::Sma { period: 10 }.value(&series).unwrap();
        let ema = Indicator::Ema { period: 10 }.value(&series).unwrap();
        assert!((ema - sma).abs() < 0.05, "ema {ema} vs sma {sma}");
    }

    #[test]
    fn highest_and_lowest_bound_the_window() {
        let series = candles(&[10.0, 50.0, 30.0]);
        // Highs are 1% above close, lows 1% below.
        let high = Indicator::HighestHigh { period: 3 }.value(&series).unwrap();
        let low = Indicator::LowestLow { period: 3 }.value(&series).unwrap();
        assert!((high - 50.5).abs() < 1e-6, "got {high}");
        assert!((low - 9.9).abs() < 1e-6, "got {low}");
    }

    #[test]
    fn rsi_is_extreme_on_one_sided_moves() {
        let up = candles(&(1..=40).map(|i| 100.0 + i as f64).collect::<Vec<_>>());
        let down = candles(&(1..=40).map(|i| 200.0 - i as f64).collect::<Vec<_>>());

        assert!(Indicator::Rsi { period: 14 }.value(&up).unwrap() > 95.0);
        assert!(Indicator::Rsi { period: 14 }.value(&down).unwrap() < 5.0);
    }

    #[test]
    fn rsi_is_mid_range_on_a_flat_series() {
        let flat = candles(&vec![100.0; 40]);
        let value = Indicator::Rsi { period: 14 }.value(&flat).unwrap();
        assert!((value - 50.0).abs() < 1e-9, "got {value}");
    }

    #[test]
    fn scaled_multiplies_its_inner_indicator() {
        let series = candles(&[10.0, 20.0, 30.0]);
        let scaled = Indicator::Scaled {
            of: Box::new(Indicator::Close),
            factor: 1.1,
        };
        assert!((scaled.value(&series).unwrap() - 33.0).abs() < 1e-9);
    }

    #[test]
    fn an_indicator_without_enough_history_has_no_value() {
        // This is the important one: returning None rather than 0.0 stops a
        // "price below SMA(200)" rule from firing on a three-bar series.
        let series = candles(&[10.0, 20.0, 30.0]);
        assert_eq!(Indicator::Sma { period: 200 }.value(&series), None);
        assert_eq!(Indicator::Rsi { period: 14 }.value(&series), None);
        assert_eq!(Indicator::Volatility { period: 20 }.value(&series), None);
    }

    #[test]
    fn indicators_ignore_bars_after_the_one_evaluated() {
        // Two series identical up to bar 30, then divergent. Evaluating the
        // shared prefix must give identical values.
        let mut base: Vec<f64> = (1..=60).map(|i| 100.0 + i as f64).collect();
        let prefix = candles(&base[..30]);
        for value in base.iter_mut().skip(30) {
            *value *= 5.0;
        }
        let tampered_prefix = candles(&base[..30]);

        for indicator in [
            Indicator::Sma { period: 10 },
            Indicator::Ema { period: 10 },
            Indicator::Rsi { period: 14 },
            Indicator::Volatility { period: 10 },
        ] {
            assert_eq!(
                indicator.value(&prefix),
                indicator.value(&tampered_prefix),
                "{indicator:?} changed when a later bar changed"
            );
        }
    }

    #[test]
    fn required_history_matches_what_the_indicator_needs() {
        for indicator in [
            Indicator::Sma { period: 20 },
            Indicator::Ema { period: 12 },
            Indicator::Rsi { period: 14 },
            Indicator::Volatility { period: 10 },
            Indicator::HighestHigh { period: 55 },
        ] {
            let needed = indicator.required_history();
            let just_enough = candles(&(0..needed).map(|i| 100.0 + i as f64).collect::<Vec<_>>());
            let one_short = candles(
                &(0..needed.saturating_sub(1))
                    .map(|i| 100.0 + i as f64)
                    .collect::<Vec<_>>(),
            );

            assert!(
                indicator.value(&just_enough).is_some(),
                "{indicator:?} claims to need {needed} bars but produced nothing with that many"
            );
            assert!(
                indicator.value(&one_short).is_none(),
                "{indicator:?} produced a value with fewer than {needed} bars"
            );
        }
    }

    #[test]
    fn indicators_round_trip_through_json() {
        let indicator = Indicator::Scaled {
            of: Box::new(Indicator::Sma { period: 20 }),
            factor: 1.02,
        };
        let json = serde_json::to_string(&indicator).unwrap();
        let restored: Indicator = serde_json::from_str(&json).unwrap();
        assert_eq!(indicator, restored);
    }
}
