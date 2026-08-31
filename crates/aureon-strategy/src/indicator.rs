//! Indicators a rule can compare against.
//!
//! Every indicator is a pure function of the candles up to and including the
//! bar being evaluated. That is not a style preference: a strategy engine that
//! could read a future bar would produce backtest results no live run could
//! reproduce, which is the single most common way an automated trading system
//! lies to its author.
//!
//! The arithmetic itself lives in [`aureon_core::indicators`], which computes
//! whole aligned series. This layer asks for the value at the final bar. Two
//! implementations of RSI — one here for rules, one there for the chart —
//! would eventually disagree, and a rule firing on a number the chart does
//! not draw is close to impossible to debug.

use aureon_core::{
    decimal_to_f64,
    indicators::{
        adx, atr, bollinger_bands, cci, ema, ichimoku, latest, macd, mfi, obv, rsi as core_rsi,
        sma, stochastic, volume_surge, vwap, williams_r, wma, PriceSource,
    },
    Candle,
};
use serde::{Deserialize, Serialize};

/// Which line of a multi-line indicator a rule reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacdLine {
    /// Fast EMA minus slow EMA.
    Macd,
    /// The signal EMA of that line.
    Signal,
    /// The gap between them; crossing zero is the crossover.
    Histogram,
}

/// Which edge of a band a rule reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandLine {
    Upper,
    Middle,
    Lower,
    /// `(upper - lower) / middle`, the measure a squeeze rule wants.
    Width,
    /// Where the close sits across the band: 0 at the lower edge, 1 at the
    /// upper, and past either end on a breakout.
    Position,
}

/// Which directional line of ADX a rule reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdxLine {
    /// Trend strength, direction-blind.
    Adx,
    PlusDi,
    MinusDi,
}

/// Which Ichimoku line a rule reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IchimokuLine {
    /// Tenkan-sen.
    Conversion,
    /// Kijun-sen.
    Base,
    /// Senkou span A, as plotted at the current bar.
    SpanA,
    /// Senkou span B, as plotted at the current bar.
    SpanB,
    /// The top of the cloud at the current bar.
    CloudTop,
    /// The bottom of the cloud at the current bar.
    CloudBottom,
}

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
    /// Linearly weighted moving average.
    Wma { period: usize },
    /// Highest high over a lookback.
    HighestHigh { period: usize },
    /// Lowest low over a lookback.
    LowestLow { period: usize },
    /// Relative Strength Index, 0–100.
    Rsi { period: usize },
    /// Standard deviation of returns over a lookback, as a fraction.
    Volatility { period: usize },
    /// One line of MACD.
    Macd {
        fast: usize,
        slow: usize,
        signal: usize,
        line: MacdLine,
    },
    /// One edge of a Bollinger band.
    Bollinger {
        period: usize,
        multiplier: f64,
        line: BandLine,
    },
    /// Average True Range, in price terms.
    Atr { period: usize },
    /// ATR as a fraction of the close, so it compares across instruments.
    AtrPercent { period: usize },
    /// One line of ADX.
    Adx { period: usize, line: AdxLine },
    /// Commodity Channel Index.
    Cci { period: usize },
    /// Stochastic %K.
    StochasticK { period: usize, smooth_k: usize },
    /// Stochastic %D.
    StochasticD {
        period: usize,
        smooth_k: usize,
        smooth_d: usize,
    },
    /// Williams %R, on a -100..0 scale.
    WilliamsR { period: usize },
    /// Money Flow Index, 0–100.
    Mfi { period: usize },
    /// Volume-weighted average price, anchored to the first bar supplied.
    Vwap,
    /// On-Balance Volume.
    Obv,
    /// This bar's volume as a multiple of the preceding average.
    VolumeSurge { period: usize },
    /// One Ichimoku line.
    Ichimoku {
        conversion: usize,
        base: usize,
        span_b: usize,
        line: IchimokuLine,
    },
    /// Return over a lookback, as a fraction.
    Momentum { period: usize },
    /// A fixed number, so a rule can compare against a price level.
    Constant { value: f64 },
    /// Another indicator scaled by a factor — `Sma(20) * 1.02` is a 2% band.
    Scaled { of: Box<Indicator>, factor: f64 },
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

            Self::Sma { period } => latest(&sma(&closes(candles), *period)),

            Self::Ema { period } => latest(&ema(&closes(candles), *period)),

            Self::Wma { period } => latest(&wma(&closes(candles), *period)),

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

            Self::Rsi { period } => latest(&core_rsi(&closes(candles), *period)),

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

            Self::Macd {
                fast,
                slow,
                signal,
                line,
            } => {
                let series = macd(&closes(candles), *fast, *slow, *signal);
                latest(match line {
                    MacdLine::Macd => &series.macd,
                    MacdLine::Signal => &series.signal,
                    MacdLine::Histogram => &series.histogram,
                })
            }

            Self::Bollinger {
                period,
                multiplier,
                line,
            } => {
                let bands = bollinger_bands(candles, *period, *multiplier, PriceSource::Close);
                match line {
                    BandLine::Upper => latest(&bands.upper),
                    BandLine::Middle => latest(&bands.middle),
                    BandLine::Lower => latest(&bands.lower),
                    BandLine::Width => latest(&bands.width),
                    BandLine::Position => {
                        let close = decimal_to_f64(&candles.last()?.close);
                        bands.position_of(candles.len() - 1, close)
                    }
                }
            }

            Self::Atr { period } => latest(&atr(candles, *period)),

            Self::AtrPercent { period } => {
                let range = latest(&atr(candles, *period))?;
                let close = decimal_to_f64(&candles.last()?.close);
                if close.abs() < f64::EPSILON {
                    return None;
                }
                Some(range / close)
            }

            Self::Adx { period, line } => {
                let series = adx(candles, *period);
                latest(match line {
                    AdxLine::Adx => &series.adx,
                    AdxLine::PlusDi => &series.plus_di,
                    AdxLine::MinusDi => &series.minus_di,
                })
            }

            Self::Cci { period } => latest(&cci(candles, *period)),

            Self::StochasticK { period, smooth_k } => {
                latest(&stochastic(candles, *period, *smooth_k, 1).k)
            }

            Self::StochasticD {
                period,
                smooth_k,
                smooth_d,
            } => latest(&stochastic(candles, *period, *smooth_k, *smooth_d).d),

            Self::WilliamsR { period } => latest(&williams_r(candles, *period)),

            Self::Mfi { period } => latest(&mfi(candles, *period)),

            Self::Vwap => latest(&vwap(candles)),

            Self::Obv => latest(&obv(candles)),

            Self::VolumeSurge { period } => latest(&volume_surge(candles, *period)),

            Self::Ichimoku {
                conversion,
                base,
                span_b,
                line,
            } => {
                let cloud = ichimoku(candles, *conversion, *base, *span_b);
                let last = candles.len() - 1;
                let span_a = cloud.span_a.get(last).copied().flatten();
                let span_b_value = cloud.span_b.get(last).copied().flatten();
                match line {
                    IchimokuLine::Conversion => cloud.conversion.get(last).copied().flatten(),
                    IchimokuLine::Base => cloud.base.get(last).copied().flatten(),
                    IchimokuLine::SpanA => span_a,
                    IchimokuLine::SpanB => span_b_value,
                    IchimokuLine::CloudTop => match (span_a, span_b_value) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        _ => None,
                    },
                    IchimokuLine::CloudBottom => match (span_a, span_b_value) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        _ => None,
                    },
                }
            }

            Self::Momentum { period } => {
                let period = (*period).max(1);
                if candles.len() < period + 1 {
                    return None;
                }
                let closes = closes(candles);
                let past = closes[closes.len() - 1 - period];
                if past.abs() < f64::EPSILON {
                    return None;
                }
                Some((closes[closes.len() - 1] - past) / past)
            }
        }
    }

    /// Bars of history this indicator needs before it produces a value.
    pub fn required_history(&self) -> usize {
        match self {
            Self::Close | Self::Constant { .. } | Self::Vwap | Self::Obv => 1,
            Self::Scaled { of, .. } => of.required_history(),
            Self::Sma { period } | Self::Ema { period } | Self::Wma { period } => (*period).max(1),
            Self::HighestHigh { period } | Self::LowestLow { period } => (*period).max(1),
            Self::Rsi { period } => (*period).max(1) + 1,
            Self::Volatility { period } => (*period).max(2) + 1,
            // The signal EMA only starts once the MACD line has run for
            // `signal` bars of its own, so the two periods add.
            Self::Macd { slow, signal, .. } => (*slow).max(1) + (*signal).max(1),
            Self::Bollinger { period, .. } => (*period).max(2),
            Self::Atr { period } | Self::AtrPercent { period } => (*period).max(1),
            // ADX is smoothed twice: once into DI, once into ADX itself.
            Self::Adx { period, .. } => (*period).max(1) * 2 + 1,
            Self::Cci { period } => (*period).max(1),
            Self::StochasticK { period, smooth_k } => (*period).max(1) + smooth_k.saturating_sub(1),
            Self::StochasticD {
                period,
                smooth_k,
                smooth_d,
            } => (*period).max(1) + smooth_k.saturating_sub(1) + smooth_d.saturating_sub(1),
            Self::WilliamsR { period } => (*period).max(1),
            Self::Mfi { period } => (*period).max(1) + 1,
            Self::VolumeSurge { period } => (*period).max(1) + 1,
            // A span plotted at the current bar was computed `base` bars ago.
            Self::Ichimoku { base, span_b, .. } => (*span_b).max(1) + (*base).max(1),
            Self::Momentum { period } => (*period).max(1) + 1,
        }
    }

    /// A label for the explanation shown next to a fired rule.
    pub fn label(&self) -> String {
        match self {
            Self::Close => "close".to_string(),
            Self::Sma { period } => format!("SMA({period})"),
            Self::Ema { period } => format!("EMA({period})"),
            Self::Wma { period } => format!("WMA({period})"),
            Self::HighestHigh { period } => format!("highest high ({period})"),
            Self::LowestLow { period } => format!("lowest low ({period})"),
            Self::Rsi { period } => format!("RSI({period})"),
            Self::Volatility { period } => format!("volatility({period})"),
            Self::Macd {
                fast, slow, line, ..
            } => {
                let suffix = match line {
                    MacdLine::Macd => "",
                    MacdLine::Signal => " signal",
                    MacdLine::Histogram => " histogram",
                };
                format!("MACD({fast},{slow}){suffix}")
            }
            Self::Bollinger { period, line, .. } => {
                let suffix = match line {
                    BandLine::Upper => "upper",
                    BandLine::Middle => "middle",
                    BandLine::Lower => "lower",
                    BandLine::Width => "width",
                    BandLine::Position => "position",
                };
                format!("Bollinger({period}) {suffix}")
            }
            Self::Atr { period } => format!("ATR({period})"),
            Self::AtrPercent { period } => format!("ATR({period}) %"),
            Self::Adx { period, line } => {
                let name = match line {
                    AdxLine::Adx => "ADX",
                    AdxLine::PlusDi => "+DI",
                    AdxLine::MinusDi => "-DI",
                };
                format!("{name}({period})")
            }
            Self::Cci { period } => format!("CCI({period})"),
            Self::StochasticK { period, .. } => format!("Stochastic %K({period})"),
            Self::StochasticD { period, .. } => format!("Stochastic %D({period})"),
            Self::WilliamsR { period } => format!("Williams %R({period})"),
            Self::Mfi { period } => format!("MFI({period})"),
            Self::Vwap => "VWAP".to_string(),
            Self::Obv => "OBV".to_string(),
            Self::VolumeSurge { period } => format!("volume surge ({period})"),
            Self::Ichimoku { line, .. } => {
                let name = match line {
                    IchimokuLine::Conversion => "Tenkan-sen",
                    IchimokuLine::Base => "Kijun-sen",
                    IchimokuLine::SpanA => "Senkou span A",
                    IchimokuLine::SpanB => "Senkou span B",
                    IchimokuLine::CloudTop => "cloud top",
                    IchimokuLine::CloudBottom => "cloud bottom",
                };
                name.to_string()
            }
            Self::Momentum { period } => format!("momentum({period})"),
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

    #[test]
    fn macd_histogram_is_the_line_minus_its_signal() {
        let series = candles(&(1..=80).map(|i| 100.0 + i as f64).collect::<Vec<_>>());
        let line = Indicator::Macd {
            fast: 12,
            slow: 26,
            signal: 9,
            line: MacdLine::Macd,
        }
        .value(&series)
        .unwrap();
        let signal = Indicator::Macd {
            fast: 12,
            slow: 26,
            signal: 9,
            line: MacdLine::Signal,
        }
        .value(&series)
        .unwrap();
        let histogram = Indicator::Macd {
            fast: 12,
            slow: 26,
            signal: 9,
            line: MacdLine::Histogram,
        }
        .value(&series)
        .unwrap();
        assert!((histogram - (line - signal)).abs() < 1e-9);
    }

    #[test]
    fn bollinger_edges_bracket_the_middle() {
        let series = candles(
            &(0..60)
                .map(|i| 100.0 + (i as f64 * 0.4).sin() * 5.0)
                .collect::<Vec<_>>(),
        );
        let band = |line| {
            Indicator::Bollinger {
                period: 20,
                multiplier: 2.0,
                line,
            }
            .value(&series)
            .unwrap()
        };
        assert!(band(BandLine::Upper) > band(BandLine::Middle));
        assert!(band(BandLine::Middle) > band(BandLine::Lower));
        assert!(band(BandLine::Width) > 0.0);
    }

    #[test]
    fn atr_percent_is_comparable_across_price_levels() {
        // The same 2% daily range on a 100 stock and a 10,000 one must read
        // the same. Raw ATR would differ by two orders of magnitude, which is
        // exactly why a cross-instrument rule needs the percentage form.
        let cheap = candles(&vec![100.0; 40]);
        let dear = candles(&vec![10_000.0; 40]);
        let cheap_value = Indicator::AtrPercent { period: 14 }.value(&cheap).unwrap();
        let dear_value = Indicator::AtrPercent { period: 14 }.value(&dear).unwrap();
        assert!((cheap_value - dear_value).abs() < 1e-9);

        let raw_cheap = Indicator::Atr { period: 14 }.value(&cheap).unwrap();
        let raw_dear = Indicator::Atr { period: 14 }.value(&dear).unwrap();
        assert!(raw_dear > raw_cheap * 50.0);
    }

    #[test]
    fn adx_reads_strong_on_a_one_way_trend() {
        let series = candles(&(1..=80).map(|i| 100.0 + i as f64).collect::<Vec<_>>());
        let strength = Indicator::Adx {
            period: 14,
            line: AdxLine::Adx,
        }
        .value(&series)
        .unwrap();
        assert!(strength > 40.0, "got {strength}");
    }

    #[test]
    fn stochastic_k_pins_high_when_price_closes_near_the_top() {
        let series = candles(&(1..=40).map(|i| 100.0 + i as f64).collect::<Vec<_>>());
        let k = Indicator::StochasticK {
            period: 14,
            smooth_k: 1,
        }
        .value(&series)
        .unwrap();
        assert!(k > 90.0, "got {k}");
    }

    #[test]
    fn williams_r_mirrors_stochastic_k() {
        let series = candles(&(1..=40).map(|i| 100.0 + i as f64).collect::<Vec<_>>());
        let k = Indicator::StochasticK {
            period: 14,
            smooth_k: 1,
        }
        .value(&series)
        .unwrap();
        let r = Indicator::WilliamsR { period: 14 }.value(&series).unwrap();
        assert!((r - (k - 100.0)).abs() < 1e-9);
    }

    #[test]
    fn volume_surge_is_one_when_volume_is_ordinary() {
        // The fixture gives every bar the same volume, so the ratio is 1.
        let series = candles(&vec![100.0; 40]);
        let surge = Indicator::VolumeSurge { period: 20 }
            .value(&series)
            .unwrap();
        assert!((surge - 1.0).abs() < 1e-9, "got {surge}");
    }

    #[test]
    fn ichimoku_cloud_edges_are_ordered() {
        let series = candles(&(1..=200).map(|i| 100.0 + i as f64).collect::<Vec<_>>());
        let line = |line| {
            Indicator::Ichimoku {
                conversion: 9,
                base: 26,
                span_b: 52,
                line,
            }
            .value(&series)
            .unwrap()
        };
        assert!(line(IchimokuLine::CloudTop) >= line(IchimokuLine::CloudBottom));
        // In a steady rally the conversion line leads the base line.
        assert!(line(IchimokuLine::Conversion) > line(IchimokuLine::Base));
    }

    #[test]
    fn momentum_measures_the_return_over_the_lookback() {
        let series = candles(&[100.0, 105.0, 110.0]);
        let value = Indicator::Momentum { period: 2 }.value(&series).unwrap();
        assert!((value - 0.10).abs() < 1e-9, "got {value}");
    }

    #[test]
    fn every_indicator_declines_to_answer_without_enough_history() {
        // The contract that keeps a rule from firing on a fresh listing: with
        // a single bar, nothing that needs a window may return a number.
        let one_bar = candles(&[100.0]);
        let needing_history = [
            Indicator::Sma { period: 20 },
            Indicator::Ema { period: 20 },
            Indicator::Wma { period: 20 },
            Indicator::Rsi { period: 14 },
            Indicator::Atr { period: 14 },
            Indicator::AtrPercent { period: 14 },
            Indicator::Cci { period: 20 },
            Indicator::Mfi { period: 14 },
            Indicator::WilliamsR { period: 14 },
            Indicator::VolumeSurge { period: 20 },
            Indicator::Momentum { period: 5 },
            Indicator::Volatility { period: 20 },
            Indicator::Adx {
                period: 14,
                line: AdxLine::Adx,
            },
            Indicator::Macd {
                fast: 12,
                slow: 26,
                signal: 9,
                line: MacdLine::Macd,
            },
            Indicator::Bollinger {
                period: 20,
                multiplier: 2.0,
                line: BandLine::Upper,
            },
            Indicator::StochasticK {
                period: 14,
                smooth_k: 3,
            },
            Indicator::Ichimoku {
                conversion: 9,
                base: 26,
                span_b: 52,
                line: IchimokuLine::SpanA,
            },
        ];
        for indicator in needing_history {
            assert_eq!(
                indicator.value(&one_bar),
                None,
                "{} answered on a single bar",
                indicator.label()
            );
        }
    }

    #[test]
    fn declared_history_is_enough_for_every_indicator_to_answer() {
        // `required_history` drives how many bars the engine fetches. If it
        // under-states what an indicator needs, rules silently never fire.
        let indicators = [
            Indicator::Sma { period: 20 },
            Indicator::Ema { period: 20 },
            Indicator::Wma { period: 20 },
            Indicator::Rsi { period: 14 },
            Indicator::Atr { period: 14 },
            Indicator::Cci { period: 20 },
            Indicator::Mfi { period: 14 },
            Indicator::WilliamsR { period: 14 },
            Indicator::VolumeSurge { period: 20 },
            Indicator::Momentum { period: 5 },
            Indicator::Volatility { period: 20 },
            Indicator::Adx {
                period: 14,
                line: AdxLine::Adx,
            },
            Indicator::Macd {
                fast: 12,
                slow: 26,
                signal: 9,
                line: MacdLine::Signal,
            },
            Indicator::Bollinger {
                period: 20,
                multiplier: 2.0,
                line: BandLine::Upper,
            },
            Indicator::StochasticD {
                period: 14,
                smooth_k: 3,
                smooth_d: 3,
            },
            Indicator::Ichimoku {
                conversion: 9,
                base: 26,
                span_b: 52,
                line: IchimokuLine::SpanA,
            },
        ];
        for indicator in indicators {
            let needed = indicator.required_history();
            // A ramp rather than a flat line, so nothing degenerates.
            let series = candles(
                &(0..needed)
                    .map(|i| 100.0 + i as f64 * 0.5)
                    .collect::<Vec<_>>(),
            );
            assert!(
                indicator.value(&series).is_some(),
                "{} needs more than the {needed} bars it declares",
                indicator.label()
            );
        }
    }

    #[test]
    fn every_indicator_agrees_with_the_core_series_it_delegates_to() {
        // This layer exists only to read the final entry of a series computed
        // in `aureon_core::indicators`. If the two ever disagree, a rule fires
        // on a number the chart does not draw.
        use aureon_core::indicators::{
            atr as core_atr, bollinger_bands as core_bands, cci as core_cci, ema as core_ema,
            latest as core_latest, macd as core_macd, mfi as core_mfi, sma as core_sma,
            wma as core_wma, PriceSource,
        };

        let series = candles(
            &(0..120)
                .map(|i| 100.0 + (i as f64 * 0.3).sin() * 8.0)
                .collect::<Vec<_>>(),
        );
        let closes: Vec<f64> = series
            .iter()
            .map(|candle| decimal_to_f64(&candle.close))
            .collect();

        let pairs: Vec<(Indicator, Option<f64>)> = vec![
            (
                Indicator::Sma { period: 20 },
                core_latest(&core_sma(&closes, 20)),
            ),
            (
                Indicator::Ema { period: 20 },
                core_latest(&core_ema(&closes, 20)),
            ),
            (
                Indicator::Wma { period: 20 },
                core_latest(&core_wma(&closes, 20)),
            ),
            (
                Indicator::Atr { period: 14 },
                core_latest(&core_atr(&series, 14)),
            ),
            (
                Indicator::Cci { period: 20 },
                core_latest(&core_cci(&series, 20)),
            ),
            (
                Indicator::Mfi { period: 14 },
                core_latest(&core_mfi(&series, 14)),
            ),
            (
                Indicator::Macd {
                    fast: 12,
                    slow: 26,
                    signal: 9,
                    line: MacdLine::Histogram,
                },
                core_latest(&core_macd(&closes, 12, 26, 9).histogram),
            ),
            (
                Indicator::Bollinger {
                    period: 20,
                    multiplier: 2.0,
                    line: BandLine::Upper,
                },
                core_latest(&core_bands(&series, 20, 2.0, PriceSource::Close).upper),
            ),
        ];

        for (indicator, expected) in pairs {
            assert_eq!(
                indicator.value(&series),
                expected,
                "{} drifted from its core series",
                indicator.label()
            );
        }
    }
}
