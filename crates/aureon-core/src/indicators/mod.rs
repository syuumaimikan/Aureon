//! Technical indicators, as pure functions of the bars up to and including the
//! one being evaluated.
//!
//! Two rules hold across this module and are load-bearing rather than stylistic:
//!
//! 1. **Alignment.** Every series returns exactly one entry per input bar.
//!    Entry `i` is the indicator's value *at bar `i`*, computed from bars
//!    `0..=i` only, and is `None` while there is not enough history. A chart
//!    can zip the result straight onto the candles, and a strategy reading
//!    index `i` during a backtest sees precisely what it would have seen live.
//!
//! 2. **No silent zeros.** A missing value is `None`, never `0.0`. An
//!    indicator that reported zero for its warm-up window would make
//!    "price below its 200-day average" fire on a freshly listed instrument —
//!    the exact class of bug that makes a backtest unreproducible.
//!
//! The functions take `&[Candle]` or `&[f64]` and allocate one output vector.
//! That is deliberate: the alternative — iterators threading rolling state —
//! reads worse at every call site, and the cost is irrelevant next to fetching
//! the candles in the first place.

mod levels;
mod momentum;
mod trend;
mod volatility;
mod volume;

pub use levels::{fibonacci_retracement, FibonacciLevel, FibonacciLevels};
pub use momentum::{cci, mfi, rsi, stochastic, williams_r, StochasticSeries};
pub use trend::{
    adx, ema, ichimoku, macd, moving_average, sma, wma, AdxSeries, IchimokuSeries, MacdSeries,
};
pub use volatility::{atr, bollinger_bands, keltner_channels, BandSeries};
pub use volume::{obv, volume_surge, vwap};

use crate::{decimal_to_f64, Candle};

/// A series aligned one-to-one with the input bars.
pub type Series = Vec<Option<f64>>;

/// Which price a single-input indicator reads off each bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PriceSource {
    Open,
    High,
    Low,
    #[default]
    Close,
    /// `(high + low) / 2`.
    Median,
    /// `(high + low + close) / 3` — the "typical price" CCI and MFI use.
    Typical,
    /// `(open + high + low + close) / 4`.
    Weighted,
}

impl PriceSource {
    /// Read this source off one bar.
    pub fn of(&self, candle: &Candle) -> f64 {
        let open = decimal_to_f64(&candle.open);
        let high = decimal_to_f64(&candle.high);
        let low = decimal_to_f64(&candle.low);
        let close = decimal_to_f64(&candle.close);
        match self {
            Self::Open => open,
            Self::High => high,
            Self::Low => low,
            Self::Close => close,
            Self::Median => (high + low) / 2.0,
            Self::Typical => (high + low + close) / 3.0,
            Self::Weighted => (open + high + low + close) / 4.0,
        }
    }

    /// Read this source off every bar.
    pub fn extract(&self, candles: &[Candle]) -> Vec<f64> {
        candles.iter().map(|candle| self.of(candle)).collect()
    }
}

/// The last value a series actually produced, ignoring trailing `None`s.
///
/// Trailing gaps are not hypothetical: an indicator can be defined on the
/// last bar and undefined on the one before it, and callers that only want
/// "where does this stand now" should not have to scan for it themselves.
pub fn latest(series: &Series) -> Option<f64> {
    series.iter().rev().find_map(|value| *value)
}

/// The typical price of every bar: `(high + low + close) / 3`.
pub fn typical_prices(candles: &[Candle]) -> Vec<f64> {
    PriceSource::Typical.extract(candles)
}

/// True range of each bar, the input to ATR, ADX and Keltner channels.
///
/// The first bar has no previous close, so its true range is its own
/// high-low span rather than `None`: every definition of ATR seeds this way,
/// and returning `None` would push the warm-up out by a bar for no gain.
pub fn true_ranges(candles: &[Candle]) -> Vec<f64> {
    candles
        .iter()
        .enumerate()
        .map(|(index, candle)| {
            let high = decimal_to_f64(&candle.high);
            let low = decimal_to_f64(&candle.low);
            if index == 0 {
                return (high - low).abs();
            }
            let previous_close = decimal_to_f64(&candles[index - 1].close);
            (high - low)
                .abs()
                .max((high - previous_close).abs())
                .max((low - previous_close).abs())
        })
        .collect()
}

/// Wilder's smoothing: an EMA with `alpha = 1 / period`.
///
/// ADX, ATR and RSI are all defined against this rather than the standard
/// `2 / (period + 1)` EMA, and using the wrong one shifts every value by
/// enough to change which side of a threshold a rule lands on.
pub(crate) fn wilder_smooth(values: &[f64], period: usize) -> Series {
    let period = period.max(1);
    let mut out = vec![None; values.len()];
    if values.len() < period {
        return out;
    }

    let seed = values[..period].iter().sum::<f64>() / period as f64;
    out[period - 1] = Some(seed);
    let mut running = seed;
    for index in period..values.len() {
        running += (values[index] - running) / period as f64;
        out[index] = Some(running);
    }
    out
}

/// Rolling mean over `period` values, aligned to the input.
pub(crate) fn rolling_mean(values: &[f64], period: usize) -> Series {
    let period = period.max(1);
    let mut out = vec![None; values.len()];
    if values.len() < period {
        return out;
    }

    let mut running = values[..period].iter().sum::<f64>();
    out[period - 1] = Some(running / period as f64);
    for index in period..values.len() {
        running += values[index] - values[index - period];
        out[index] = Some(running / period as f64);
    }
    out
}

/// Population standard deviation over a rolling window.
///
/// Population rather than sample, because Bollinger's own definition is the
/// population figure and matching a published chart matters more here than
/// the estimator argument.
pub(crate) fn rolling_std(values: &[f64], period: usize) -> Series {
    let period = period.max(1);
    let mut out = vec![None; values.len()];
    if values.len() < period || period < 2 {
        return out;
    }

    for index in (period - 1)..values.len() {
        let window = &values[index + 1 - period..=index];
        let mean = window.iter().sum::<f64>() / period as f64;
        let variance = window
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / period as f64;
        out[index] = Some(variance.sqrt());
    }
    out
}

#[cfg(test)]
pub(crate) mod test_support {
    use chrono::{DateTime, Duration, TimeZone, Utc};
    use rust_decimal::Decimal;

    use crate::Candle;

    pub fn epoch() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap()
    }

    fn decimal(value: f64) -> Decimal {
        Decimal::from_f64_retain(value)
            .unwrap_or_default()
            .round_dp(8)
    }

    /// Bars built from `(open, high, low, close, volume)` tuples, one day apart.
    pub fn candles(rows: &[(f64, f64, f64, f64, f64)]) -> Vec<Candle> {
        rows.iter()
            .enumerate()
            .map(|(index, (open, high, low, close, volume))| Candle {
                timestamp: epoch() + Duration::days(index as i64),
                open: decimal(*open),
                high: decimal(*high),
                low: decimal(*low),
                close: decimal(*close),
                volume: decimal(*volume),
            })
            .collect()
    }

    /// Bars whose closes are `closes`, with a plausible OHLC span around each.
    pub fn from_closes(closes: &[f64]) -> Vec<Candle> {
        let rows: Vec<(f64, f64, f64, f64, f64)> = closes
            .iter()
            .enumerate()
            .map(|(index, close)| {
                let open = if index == 0 {
                    *close
                } else {
                    closes[index - 1]
                };
                (
                    open,
                    open.max(*close) + 0.5,
                    open.min(*close) - 0.5,
                    *close,
                    1_000.0,
                )
            })
            .collect();
        candles(&rows)
    }

    pub fn assert_close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("indicator should have a value here");
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{
        latest, rolling_mean, rolling_std, test_support::assert_close, test_support::from_closes,
        true_ranges, wilder_smooth, PriceSource,
    };

    #[test]
    fn rolling_mean_is_aligned_and_warms_up_as_none() {
        let mean = rolling_mean(&[1.0, 2.0, 3.0, 4.0], 3);
        assert_eq!(mean.len(), 4);
        assert_eq!(mean[0], None);
        assert_eq!(mean[1], None);
        assert_close(mean[2], 2.0);
        assert_close(mean[3], 3.0);
    }

    #[test]
    fn rolling_mean_matches_a_direct_average_after_many_slides() {
        // The incremental sum could drift from the naive average; over a long
        // series with mixed magnitudes it must not.
        let values: Vec<f64> = (0..500)
            .map(|i| (i as f64 * 0.37).sin() * 1_000.0)
            .collect();
        let mean = rolling_mean(&values, 20);
        for index in 19..values.len() {
            let direct = values[index - 19..=index].iter().sum::<f64>() / 20.0;
            assert!((mean[index].unwrap() - direct).abs() < 1e-9);
        }
    }

    #[test]
    fn rolling_std_of_a_flat_series_is_zero() {
        let deviation = rolling_std(&[5.0; 6], 4);
        assert_close(deviation[5], 0.0);
    }

    #[test]
    fn wilder_smoothing_seeds_on_the_simple_average() {
        let smoothed = wilder_smooth(&[2.0, 4.0, 6.0, 8.0], 2);
        assert_eq!(smoothed[0], None);
        assert_close(smoothed[1], 3.0);
        // 3 + (6 - 3) / 2
        assert_close(smoothed[2], 4.5);
        // 4.5 + (8 - 4.5) / 2
        assert_close(smoothed[3], 6.25);
    }

    #[test]
    fn true_range_seeds_on_the_first_bar_span() {
        let candles = from_closes(&[10.0, 11.0]);
        let ranges = true_ranges(&candles);
        assert_eq!(ranges.len(), 2);
        assert!(ranges[0] > 0.0);
    }

    #[test]
    fn typical_price_averages_high_low_and_close() {
        let candles = from_closes(&[10.0]);
        let candle = &candles[0];
        let expected = (10.5 + 9.5 + 10.0) / 3.0;
        assert!((PriceSource::Typical.of(candle) - expected).abs() < 1e-9);
    }

    #[test]
    fn latest_skips_a_trailing_gap() {
        assert_eq!(latest(&vec![Some(1.0), Some(2.0), None]), Some(2.0));
        assert_eq!(latest(&vec![None, None]), None);
    }
}
