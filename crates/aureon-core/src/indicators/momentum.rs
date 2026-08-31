//! Momentum oscillators: RSI, Stochastic, CCI, MFI and Williams %R.

use serde::{Deserialize, Serialize};

use super::{rolling_mean, typical_prices, wilder_smooth, Series};
use crate::{decimal_to_f64, Candle};

/// Wilder's Relative Strength Index, 0–100.
///
/// Wilder-smoothed rather than a plain average of the last `period` changes.
/// The plain version — common in quick implementations — makes RSI jump when
/// a large bar leaves the window rather than when price does something, and
/// the two disagree by enough to flip an oversold rule.
pub fn rsi(values: &[f64], period: usize) -> Series {
    let period = period.max(1);
    let mut out = vec![None; values.len()];
    if values.len() < period + 1 {
        return out;
    }

    let mut gains = Vec::with_capacity(values.len() - 1);
    let mut losses = Vec::with_capacity(values.len() - 1);
    for window in values.windows(2) {
        let change = window[1] - window[0];
        gains.push(change.max(0.0));
        losses.push((-change).max(0.0));
    }

    let average_gain = wilder_smooth(&gains, period);
    let average_loss = wilder_smooth(&losses, period);

    for offset in 0..gains.len() {
        let (Some(gain), Some(loss)) = (average_gain[offset], average_loss[offset]) else {
            continue;
        };
        // No losses at all in the window is a genuine 100, not a division
        // error: every bar in the lookback closed up.
        let value = if loss.abs() < f64::EPSILON {
            if gain.abs() < f64::EPSILON {
                50.0
            } else {
                100.0
            }
        } else {
            100.0 - 100.0 / (1.0 + gain / loss)
        };
        out[offset + 1] = Some(value);
    }
    out
}

/// The stochastic oscillator's raw and smoothed lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StochasticSeries {
    /// %K — where the close sits in the recent high-low range, 0–100.
    pub k: Series,
    /// %D — the moving average of %K.
    pub d: Series,
}

/// Stochastic oscillator over `period`, with %K smoothed by `smooth_k` and %D
/// the `smooth_d`-period average of that. 14/1/3 is the classic fast setting;
/// 14/3/3 the slow one.
pub fn stochastic(
    candles: &[Candle],
    period: usize,
    smooth_k: usize,
    smooth_d: usize,
) -> StochasticSeries {
    let period = period.max(1);
    let length = candles.len();
    let mut raw_k = vec![None; length];
    if length >= period {
        for index in (period - 1)..length {
            let window = &candles[index + 1 - period..=index];
            let highest = window
                .iter()
                .map(|candle| decimal_to_f64(&candle.high))
                .fold(f64::MIN, f64::max);
            let lowest = window
                .iter()
                .map(|candle| decimal_to_f64(&candle.low))
                .fold(f64::MAX, f64::min);
            let close = decimal_to_f64(&candles[index].close);
            // A window with no range at all — a halted or untraded instrument —
            // is dead centre rather than a division by zero.
            raw_k[index] = Some(if (highest - lowest).abs() < f64::EPSILON {
                50.0
            } else {
                100.0 * (close - lowest) / (highest - lowest)
            });
        }
    }

    let k = smooth_defined(&raw_k, smooth_k);
    let d = smooth_defined(&k, smooth_d);
    StochasticSeries { k, d }
}

/// Commodity Channel Index over the typical price.
///
/// The denominator is the *mean absolute* deviation, not the standard
/// deviation, and Lambert's 0.015 constant is what puts roughly 70–80% of
/// readings inside ±100.
pub fn cci(candles: &[Candle], period: usize) -> Series {
    let period = period.max(1);
    let typical = typical_prices(candles);
    let mean = rolling_mean(&typical, period);
    let mut out = vec![None; candles.len()];
    if candles.len() < period {
        return out;
    }

    for index in (period - 1)..candles.len() {
        let Some(mean_value) = mean[index] else {
            continue;
        };
        let window = &typical[index + 1 - period..=index];
        let mean_deviation = window
            .iter()
            .map(|value| (value - mean_value).abs())
            .sum::<f64>()
            / period as f64;
        if mean_deviation.abs() < f64::EPSILON {
            out[index] = Some(0.0);
            continue;
        }
        out[index] = Some((typical[index] - mean_value) / (0.015 * mean_deviation));
    }
    out
}

/// Money Flow Index — RSI's construction applied to volume-weighted typical
/// price, so it reads 0–100 but responds to money moving rather than price
/// alone.
pub fn mfi(candles: &[Candle], period: usize) -> Series {
    let period = period.max(1);
    let typical = typical_prices(candles);
    let mut out = vec![None; candles.len()];
    if candles.len() < period + 1 {
        return out;
    }

    let mut positive = Vec::with_capacity(candles.len() - 1);
    let mut negative = Vec::with_capacity(candles.len() - 1);
    for index in 1..candles.len() {
        let flow = typical[index] * decimal_to_f64(&candles[index].volume);
        if typical[index] > typical[index - 1] {
            positive.push(flow);
            negative.push(0.0);
        } else if typical[index] < typical[index - 1] {
            positive.push(0.0);
            negative.push(flow);
        } else {
            // An unchanged typical price is neither inflow nor outflow.
            positive.push(0.0);
            negative.push(0.0);
        }
    }

    for offset in (period - 1)..positive.len() {
        let inflow = positive[offset + 1 - period..=offset].iter().sum::<f64>();
        let outflow = negative[offset + 1 - period..=offset].iter().sum::<f64>();
        let value = if outflow.abs() < f64::EPSILON {
            if inflow.abs() < f64::EPSILON {
                50.0
            } else {
                100.0
            }
        } else {
            100.0 - 100.0 / (1.0 + inflow / outflow)
        };
        out[offset + 1] = Some(value);
    }
    out
}

/// Williams %R, the stochastic's mirror on a -100..0 scale.
pub fn williams_r(candles: &[Candle], period: usize) -> Series {
    stochastic(candles, period, 1, 1)
        .k
        .into_iter()
        .map(|value| value.map(|value| value - 100.0))
        .collect()
}

/// Average a series over its defined values, keeping the alignment.
///
/// Averaging across `None` holes as if they were zero would drag the smoothed
/// line toward zero through the whole warm-up.
fn smooth_defined(series: &Series, period: usize) -> Series {
    if period <= 1 {
        return series.clone();
    }
    let defined: Vec<f64> = series.iter().flatten().copied().collect();
    let smoothed = rolling_mean(&defined, period);
    let mut out = vec![None; series.len()];
    let Some(offset) = series.iter().position(|value| value.is_some()) else {
        return out;
    };
    for (index, value) in smoothed.into_iter().enumerate() {
        out[offset + index] = value;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{assert_close, candles, from_closes};
    use super::{cci, mfi, rsi, stochastic, williams_r};

    #[test]
    fn rsi_of_an_unbroken_rally_is_one_hundred() {
        let values: Vec<f64> = (0..40).map(|index| 100.0 + index as f64).collect();
        assert_close(rsi(&values, 14).pop().flatten(), 100.0);
    }

    #[test]
    fn rsi_of_an_unbroken_slide_is_zero() {
        let values: Vec<f64> = (0..40).map(|index| 100.0 - index as f64).collect();
        assert_close(rsi(&values, 14).pop().flatten(), 0.0);
    }

    #[test]
    fn rsi_of_a_flat_line_sits_at_the_midpoint() {
        assert_close(rsi(&[50.0; 40], 14).pop().flatten(), 50.0);
    }

    #[test]
    fn rsi_stays_inside_its_scale() {
        let values: Vec<f64> = (0..200)
            .map(|index| 100.0 + (index as f64 * 0.7).sin() * 20.0)
            .collect();
        for value in rsi(&values, 14).into_iter().flatten() {
            assert!((0.0..=100.0).contains(&value), "RSI out of range: {value}");
        }
    }

    #[test]
    fn rsi_warms_up_as_none() {
        let series = rsi(&[1.0, 2.0, 3.0], 14);
        assert!(series.iter().all(Option::is_none));
    }

    #[test]
    fn stochastic_pins_to_the_top_when_price_closes_at_the_high() {
        // Every close is that bar's high, so %K is 100 across the window.
        let rows: Vec<(f64, f64, f64, f64, f64)> = (0..30)
            .map(|index| {
                let base = 100.0 + index as f64;
                (base, base, base - 2.0, base, 1_000.0)
            })
            .collect();
        let result = stochastic(&candles(&rows), 14, 1, 3);
        assert_close(result.k.last().copied().flatten(), 100.0);
    }

    #[test]
    fn stochastic_d_lags_k() {
        let bars = from_closes(
            &(0..40)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let result = stochastic(&bars, 14, 3, 3);
        let k_start = result.k.iter().position(|value| value.is_some()).unwrap();
        let d_start = result.d.iter().position(|value| value.is_some()).unwrap();
        assert!(d_start > k_start);
    }

    #[test]
    fn stochastic_survives_a_flat_window() {
        let rows = vec![(10.0, 10.0, 10.0, 10.0, 100.0); 20];
        let result = stochastic(&candles(&rows), 14, 1, 3);
        assert_close(result.k.last().copied().flatten(), 50.0);
    }

    #[test]
    fn cci_is_positive_above_the_average_and_negative_below() {
        let rising = from_closes(
            &(0..40)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let falling = from_closes(
            &(0..40)
                .map(|index| 140.0 - index as f64)
                .collect::<Vec<_>>(),
        );
        assert!(cci(&rising, 20).iter().flatten().last().copied().unwrap() > 0.0);
        assert!(cci(&falling, 20).iter().flatten().last().copied().unwrap() < 0.0);
    }

    #[test]
    fn mfi_reads_high_when_every_bar_rises_on_volume() {
        let bars = from_closes(
            &(0..40)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        assert_close(mfi(&bars, 14).iter().flatten().last().copied(), 100.0);
    }

    #[test]
    fn mfi_separates_a_heavy_selloff_from_a_light_one() {
        // Same price path; the second version does its down bars on far more
        // volume, so money flow must read weaker.
        let path: Vec<f64> = (0..40)
            .map(|index| if index % 2 == 0 { 100.0 } else { 99.0 })
            .collect();
        let light: Vec<(f64, f64, f64, f64, f64)> = path
            .iter()
            .map(|close| (*close, close + 0.5, close - 0.5, *close, 1_000.0))
            .collect();
        let heavy: Vec<(f64, f64, f64, f64, f64)> = path
            .iter()
            .enumerate()
            .map(|(index, close)| {
                let volume = if index % 2 == 1 { 10_000.0 } else { 1_000.0 };
                (*close, close + 0.5, close - 0.5, *close, volume)
            })
            .collect();
        let light_value = mfi(&candles(&light), 14)
            .iter()
            .flatten()
            .last()
            .copied()
            .unwrap();
        let heavy_value = mfi(&candles(&heavy), 14)
            .iter()
            .flatten()
            .last()
            .copied()
            .unwrap();
        assert!(heavy_value < light_value);
    }

    #[test]
    fn williams_r_is_the_stochastic_shifted_onto_a_negative_scale() {
        let bars = from_closes(
            &(0..40)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let k = stochastic(&bars, 14, 1, 1)
            .k
            .last()
            .copied()
            .flatten()
            .unwrap();
        assert_close(williams_r(&bars, 14).last().copied().flatten(), k - 100.0);
    }
}
