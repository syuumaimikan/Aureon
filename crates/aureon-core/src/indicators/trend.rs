//! Trend indicators: moving averages, MACD, ADX and the Ichimoku cloud.

use serde::{Deserialize, Serialize};

use super::{rolling_mean, wilder_smooth, PriceSource, Series};
use crate::{decimal_to_f64, Candle};

/// Simple moving average.
pub fn sma(values: &[f64], period: usize) -> Series {
    rolling_mean(values, period)
}

/// Exponential moving average with the standard `2 / (period + 1)` smoothing.
///
/// Seeded on the simple average of the first `period` values rather than on
/// the first value alone. Seeding on one value lets that single bar dominate
/// the whole early series, which shows up on a chart as a long-tailed hook
/// that no other tool draws.
pub fn ema(values: &[f64], period: usize) -> Series {
    let period = period.max(1);
    let mut out = vec![None; values.len()];
    if values.len() < period {
        return out;
    }

    let alpha = 2.0 / (period as f64 + 1.0);
    let mut running = values[..period].iter().sum::<f64>() / period as f64;
    out[period - 1] = Some(running);
    for index in period..values.len() {
        running += alpha * (values[index] - running);
        out[index] = Some(running);
    }
    out
}

/// Linearly weighted moving average — weight `k` on the value `k` bars back
/// from the oldest in the window, so the newest bar carries the most.
pub fn wma(values: &[f64], period: usize) -> Series {
    let period = period.max(1);
    let mut out = vec![None; values.len()];
    if values.len() < period {
        return out;
    }

    let denominator = (period * (period + 1)) as f64 / 2.0;
    for index in (period - 1)..values.len() {
        let window = &values[index + 1 - period..=index];
        let weighted = window
            .iter()
            .enumerate()
            .map(|(offset, value)| value * (offset + 1) as f64)
            .sum::<f64>();
        out[index] = Some(weighted / denominator);
    }
    out
}

/// MACD line, its signal line, and the histogram between them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MacdSeries {
    /// Fast EMA minus slow EMA.
    pub macd: Series,
    /// EMA of the MACD line.
    pub signal: Series,
    /// `macd - signal`. Crossing zero is the crossover the line pair shows.
    pub histogram: Series,
}

/// MACD over `fast`/`slow`/`signal` periods — conventionally 12, 26, 9.
///
/// The signal EMA is computed over the MACD line's *defined* values and then
/// mapped back onto the original bar positions. Running an EMA over a vector
/// with `None` holes filled as zero would drag the signal line toward zero
/// for the whole warm-up, which is a wrong number rather than a missing one.
pub fn macd(values: &[f64], fast: usize, slow: usize, signal: usize) -> MacdSeries {
    let fast_line = ema(values, fast);
    let slow_line = ema(values, slow);

    let macd_line: Series = fast_line
        .iter()
        .zip(slow_line.iter())
        .map(|(fast, slow)| match (fast, slow) {
            (Some(fast), Some(slow)) => Some(fast - slow),
            _ => None,
        })
        .collect();

    let defined: Vec<f64> = macd_line.iter().flatten().copied().collect();
    let first_defined = macd_line.iter().position(|value| value.is_some());
    let signal_over_defined = ema(&defined, signal);

    let mut signal_line = vec![None; macd_line.len()];
    if let Some(offset) = first_defined {
        for (index, value) in signal_over_defined.into_iter().enumerate() {
            signal_line[offset + index] = value;
        }
    }

    let histogram = macd_line
        .iter()
        .zip(signal_line.iter())
        .map(|(macd, signal)| match (macd, signal) {
            (Some(macd), Some(signal)) => Some(macd - signal),
            _ => None,
        })
        .collect();

    MacdSeries {
        macd: macd_line,
        signal: signal_line,
        histogram,
    }
}

/// ADX with the two directional indicators that produce it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdxSeries {
    /// Trend strength, 0–100. Direction-blind: a hard downtrend reads high.
    pub adx: Series,
    /// Positive directional indicator.
    pub plus_di: Series,
    /// Negative directional indicator.
    pub minus_di: Series,
}

/// Wilder's Average Directional Index.
pub fn adx(candles: &[Candle], period: usize) -> AdxSeries {
    let period = period.max(1);
    let length = candles.len();
    let empty = AdxSeries {
        adx: vec![None; length],
        plus_di: vec![None; length],
        minus_di: vec![None; length],
    };
    if length < 2 {
        return empty;
    }

    // Directional movement is only counted when one side's move strictly
    // exceeds the other's; an inside bar contributes nothing to either.
    let mut plus_dm = Vec::with_capacity(length - 1);
    let mut minus_dm = Vec::with_capacity(length - 1);
    let mut ranges = Vec::with_capacity(length - 1);
    for index in 1..length {
        let high = decimal_to_f64(&candles[index].high);
        let low = decimal_to_f64(&candles[index].low);
        let previous_high = decimal_to_f64(&candles[index - 1].high);
        let previous_low = decimal_to_f64(&candles[index - 1].low);
        let previous_close = decimal_to_f64(&candles[index - 1].close);

        let up_move = high - previous_high;
        let down_move = previous_low - low;
        plus_dm.push(if up_move > down_move && up_move > 0.0 {
            up_move
        } else {
            0.0
        });
        minus_dm.push(if down_move > up_move && down_move > 0.0 {
            down_move
        } else {
            0.0
        });
        ranges.push(
            (high - low)
                .abs()
                .max((high - previous_close).abs())
                .max((low - previous_close).abs()),
        );
    }

    let smoothed_range = wilder_smooth(&ranges, period);
    let smoothed_plus = wilder_smooth(&plus_dm, period);
    let smoothed_minus = wilder_smooth(&minus_dm, period);

    let mut plus_di = vec![None; length];
    let mut minus_di = vec![None; length];
    let mut dx = Vec::new();
    let mut dx_positions = Vec::new();

    for offset in 0..ranges.len() {
        // Offset `k` describes the move into bar `k + 1`.
        let bar = offset + 1;
        let (Some(range), Some(plus), Some(minus)) = (
            smoothed_range[offset],
            smoothed_plus[offset],
            smoothed_minus[offset],
        ) else {
            continue;
        };
        if range.abs() < f64::EPSILON {
            continue;
        }
        let plus_value = 100.0 * plus / range;
        let minus_value = 100.0 * minus / range;
        plus_di[bar] = Some(plus_value);
        minus_di[bar] = Some(minus_value);

        let sum = plus_value + minus_value;
        if sum.abs() > f64::EPSILON {
            dx.push(100.0 * (plus_value - minus_value).abs() / sum);
            dx_positions.push(bar);
        }
    }

    let smoothed_dx = wilder_smooth(&dx, period);
    let mut adx_series = vec![None; length];
    for (index, value) in smoothed_dx.into_iter().enumerate() {
        if let Some(value) = value {
            adx_series[dx_positions[index]] = Some(value);
        }
    }

    AdxSeries {
        adx: adx_series,
        plus_di,
        minus_di,
    }
}

/// The five Ichimoku lines.
///
/// Two of them are shifted in time, and the direction of each shift is what
/// makes the indicator honest or misleading:
///
/// - The spans are shifted **forward**, into bars that have not happened. They
///   are drawn ahead of price, and index `i` of a span holds the value plotted
///   at bar `i`, computed from data at bar `i - displacement`. No future data
///   is read; the cloud ahead of the last candle is simply not in these
///   vectors, and [`IchimokuSeries::future_cloud`] returns it separately.
/// - The lagging line is shifted **backward**, so index `i` holds today's
///   close plotted at bar `i - displacement`. Reading it as if it were a
///   value available at bar `i` would be a lookahead bug — hence the name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IchimokuSeries {
    /// Tenkan-sen, the conversion line.
    pub conversion: Series,
    /// Kijun-sen, the base line.
    pub base: Series,
    /// Senkou span A, displaced forward.
    pub span_a: Series,
    /// Senkou span B, displaced forward.
    pub span_b: Series,
    /// Chikou span, today's close displaced backward.
    pub lagging: Series,
    /// The cloud beyond the final bar: `(span_a, span_b)` per future bar.
    pub future_span_a: Vec<f64>,
    pub future_span_b: Vec<f64>,
}

impl IchimokuSeries {
    /// The cloud that extends past the last candle, oldest first.
    pub fn future_cloud(&self) -> Vec<(f64, f64)> {
        self.future_span_a
            .iter()
            .copied()
            .zip(self.future_span_b.iter().copied())
            .collect()
    }
}

/// Ichimoku Kinkō Hyō over `conversion`/`base`/`span_b` periods — 9, 26, 52
/// by convention, with the displacement equal to the base period.
pub fn ichimoku(
    candles: &[Candle],
    conversion_period: usize,
    base_period: usize,
    span_b_period: usize,
) -> IchimokuSeries {
    let length = candles.len();
    let conversion = midpoint_channel(candles, conversion_period);
    let base = midpoint_channel(candles, base_period);
    let span_b_raw = midpoint_channel(candles, span_b_period);
    let displacement = base_period.max(1);

    let span_a_raw: Series = conversion
        .iter()
        .zip(base.iter())
        .map(|(conversion, base)| match (conversion, base) {
            (Some(conversion), Some(base)) => Some((conversion + base) / 2.0),
            _ => None,
        })
        .collect();

    // Forward displacement: value computed at bar `i` is plotted at
    // `i + displacement`. Anything past the end of the series is the future
    // cloud and goes in its own vector rather than being dropped.
    let mut span_a = vec![None; length];
    let mut span_b = vec![None; length];
    let mut future_span_a = Vec::new();
    let mut future_span_b = Vec::new();
    for index in 0..length {
        let target = index + displacement;
        if target < length {
            span_a[target] = span_a_raw[index];
            span_b[target] = span_b_raw[index];
        } else if let (Some(a), Some(b)) = (span_a_raw[index], span_b_raw[index]) {
            future_span_a.push(a);
            future_span_b.push(b);
        }
    }

    // Backward displacement for the lagging line.
    let mut lagging = vec![None; length];
    for index in 0..length {
        if index >= displacement {
            lagging[index - displacement] = Some(decimal_to_f64(&candles[index].close));
        }
    }

    IchimokuSeries {
        conversion,
        base,
        span_a,
        span_b,
        lagging,
        future_span_a,
        future_span_b,
    }
}

/// The midpoint of the highest high and lowest low over `period` bars — the
/// building block every Ichimoku line except the lagging one is made of.
fn midpoint_channel(candles: &[Candle], period: usize) -> Series {
    let period = period.max(1);
    let mut out = vec![None; candles.len()];
    if candles.len() < period {
        return out;
    }

    for index in (period - 1)..candles.len() {
        let window = &candles[index + 1 - period..=index];
        let highest = window
            .iter()
            .map(|candle| decimal_to_f64(&candle.high))
            .fold(f64::MIN, f64::max);
        let lowest = window
            .iter()
            .map(|candle| decimal_to_f64(&candle.low))
            .fold(f64::MAX, f64::min);
        out[index] = Some((highest + lowest) / 2.0);
    }
    out
}

/// The moving average a caller names by string, for the indicator API.
pub fn moving_average(
    kind: &str,
    candles: &[Candle],
    period: usize,
    source: PriceSource,
) -> Series {
    let values = source.extract(candles);
    match kind {
        "ema" => ema(&values, period),
        "wma" => wma(&values, period),
        _ => sma(&values, period),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{assert_close, candles, from_closes};
    use super::{adx, ema, ichimoku, macd, sma, wma};

    #[test]
    fn sma_averages_the_window() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0];
        let averaged = sma(&values, 5);
        assert_close(averaged[4], 3.0);
    }

    #[test]
    fn ema_of_a_constant_series_is_that_constant() {
        let averaged = ema(&[7.0; 30], 10);
        assert_close(averaged[29], 7.0);
    }

    #[test]
    fn ema_seeds_on_the_simple_average_not_the_first_bar() {
        // Seeded on the first value, a 3-period EMA of [100, 1, 1, 1] would
        // still be far above 1 here. Seeded on the average of the first three,
        // it starts at 34 and decays from there.
        let averaged = ema(&[100.0, 1.0, 1.0, 1.0], 3);
        assert_close(averaged[2], 34.0);
        assert_close(averaged[3], 34.0 + 0.5 * (1.0 - 34.0));
    }

    #[test]
    fn wma_leans_on_the_newest_bar() {
        // (1*1 + 2*2 + 3*3) / 6
        let averaged = wma(&[1.0, 2.0, 3.0], 3);
        assert_close(averaged[2], 14.0 / 6.0);
    }

    #[test]
    fn wma_is_above_sma_while_prices_rise() {
        let values: Vec<f64> = (1..=20).map(|value| value as f64).collect();
        let weighted = wma(&values, 10).pop().flatten().unwrap();
        let simple = sma(&values, 10).pop().flatten().unwrap();
        assert!(weighted > simple);
    }

    #[test]
    fn macd_histogram_is_the_gap_between_line_and_signal() {
        let values: Vec<f64> = (0..80).map(|index| 100.0 + (index as f64 * 0.2)).collect();
        let result = macd(&values, 12, 26, 9);
        let last = result.macd.len() - 1;
        let expected = result.macd[last].unwrap() - result.signal[last].unwrap();
        assert_close(result.histogram[last], expected);
    }

    #[test]
    fn macd_is_positive_in_an_uptrend_and_negative_in_a_downtrend() {
        let rising: Vec<f64> = (0..80).map(|index| 100.0 + index as f64).collect();
        let falling: Vec<f64> = rising.iter().rev().copied().collect();
        assert!(macd(&rising, 12, 26, 9).macd.last().unwrap().unwrap() > 0.0);
        assert!(macd(&falling, 12, 26, 9).macd.last().unwrap().unwrap() < 0.0);
    }

    #[test]
    fn macd_signal_never_starts_before_the_macd_line() {
        let values: Vec<f64> = (0..60)
            .map(|index| 50.0 + (index as f64 * 0.31).sin())
            .collect();
        let result = macd(&values, 12, 26, 9);
        let macd_start = result
            .macd
            .iter()
            .position(|value| value.is_some())
            .unwrap();
        let signal_start = result
            .signal
            .iter()
            .position(|value| value.is_some())
            .unwrap();
        assert!(signal_start >= macd_start);
    }

    #[test]
    fn adx_rises_on_a_one_way_trend() {
        let trending = from_closes(
            &(0..60)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let result = adx(&trending, 14);
        let strength = result.adx.iter().flatten().last().copied().unwrap();
        assert!(
            strength > 40.0,
            "one-way trend should read strong: {strength}"
        );
    }

    #[test]
    fn adx_stays_low_when_price_oscillates() {
        // A swing of real amplitude in both directions, so both directional
        // indicators get fed. A strict two-bar alternation would not test
        // anything: every bar after the first shares the same high and low,
        // so neither +DM nor -DM ever moves again.
        let chop: Vec<f64> = (0..120)
            .map(|index| 100.0 + (index as f64 * 0.5).sin() * 6.0)
            .collect();
        let result = adx(&from_closes(&chop), 14);
        let strength = result.adx.iter().flatten().last().copied().unwrap();
        assert!(
            strength < 25.0,
            "chop should not read as a trend: {strength}"
        );
    }

    #[test]
    fn adx_directional_indicators_agree_with_the_trend() {
        let rising = from_closes(
            &(0..60)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let result = adx(&rising, 14);
        let plus = result.plus_di.iter().flatten().last().copied().unwrap();
        let minus = result.minus_di.iter().flatten().last().copied().unwrap();
        assert!(plus > minus);
    }

    #[test]
    fn ichimoku_spans_are_displaced_forward_without_reading_the_future() {
        let bars = from_closes(
            &(0..120)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let cloud = ichimoku(&bars, 9, 26, 52);

        // Span A at bar 60 must equal the raw value computed at bar 34.
        let conversion = cloud.conversion[34].unwrap();
        let base = cloud.base[34].unwrap();
        assert_close(cloud.span_a[60], (conversion + base) / 2.0);

        // And the cloud beyond the last bar is 26 bars long, held separately.
        assert_eq!(cloud.future_span_a.len(), 26);
        assert_eq!(cloud.future_cloud().len(), 26);
    }

    #[test]
    fn ichimoku_lagging_line_is_displaced_backward() {
        let bars = from_closes(
            &(0..120)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let cloud = ichimoku(&bars, 9, 26, 52);
        // The close of bar 100 is plotted at bar 74.
        assert_close(cloud.lagging[74], 100.0 + 100.0);
        // The last 26 bars have nothing to lag onto them yet.
        assert_eq!(cloud.lagging[119], None);
    }

    #[test]
    fn indicators_are_short_series_safe() {
        let tiny = candles(&[(1.0, 2.0, 0.5, 1.5, 10.0)]);
        assert_eq!(adx(&tiny, 14).adx.len(), 1);
        assert_eq!(ichimoku(&tiny, 9, 26, 52).conversion.len(), 1);
        assert!(sma(&[1.0], 14).iter().all(Option::is_none));
    }
}
