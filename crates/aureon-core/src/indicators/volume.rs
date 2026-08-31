//! Volume indicators: VWAP, OBV and relative volume.

use super::{rolling_mean, typical_prices, Series};
use crate::{decimal_to_f64, Candle};

/// Volume-weighted average price, accumulated from the first bar given.
///
/// VWAP is a *session* statistic: the anchor is whatever bar the caller
/// passed first. Handing this the last 500 daily bars produces a 500-day
/// running VWAP, which is a legitimate anchored VWAP but is not the intraday
/// figure a desk means by the name. Slice to the session before calling.
pub fn vwap(candles: &[Candle]) -> Series {
    let typical = typical_prices(candles);
    let mut out = vec![None; candles.len()];
    let mut cumulative_value = 0.0;
    let mut cumulative_volume = 0.0;

    for index in 0..candles.len() {
        let volume = decimal_to_f64(&candles[index].volume);
        cumulative_value += typical[index] * volume;
        cumulative_volume += volume;
        // With no volume recorded at all — an untraded session, or a feed that
        // omits it — the typical price is the only honest answer.
        out[index] = Some(if cumulative_volume.abs() < f64::EPSILON {
            typical[index]
        } else {
            cumulative_value / cumulative_volume
        });
    }
    out
}

/// On-Balance Volume: a running total that adds the bar's volume on an up
/// close and subtracts it on a down close.
///
/// The level is arbitrary — it depends entirely on where the series starts —
/// so only its slope and its divergence from price carry information.
pub fn obv(candles: &[Candle]) -> Series {
    let mut out = vec![None; candles.len()];
    if candles.is_empty() {
        return out;
    }

    let mut running = 0.0;
    out[0] = Some(0.0);
    for index in 1..candles.len() {
        let close = decimal_to_f64(&candles[index].close);
        let previous = decimal_to_f64(&candles[index - 1].close);
        let volume = decimal_to_f64(&candles[index].volume);
        if close > previous {
            running += volume;
        } else if close < previous {
            running -= volume;
        }
        out[index] = Some(running);
    }
    out
}

/// Each bar's volume as a multiple of the average over the preceding `period`
/// bars — 3.0 means "three times normal".
///
/// The average deliberately excludes the bar being measured. Including it
/// would let a genuine spike inflate its own baseline and read smaller than
/// it is, which defeats the point of the measure.
pub fn volume_surge(candles: &[Candle], period: usize) -> Series {
    let period = period.max(1);
    let volumes: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.volume))
        .collect();
    let baseline = rolling_mean(&volumes, period);
    let mut out = vec![None; candles.len()];

    for index in 0..candles.len() {
        if index == 0 {
            continue;
        }
        let Some(average) = baseline[index - 1] else {
            continue;
        };
        if average.abs() < f64::EPSILON {
            continue;
        }
        out[index] = Some(volumes[index] / average);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{assert_close, candles};
    use super::{obv, volume_surge, vwap};

    #[test]
    fn vwap_of_constant_price_is_that_price() {
        let rows = vec![(10.0, 10.0, 10.0, 10.0, 500.0); 5];
        assert_close(vwap(&candles(&rows)).pop().flatten(), 10.0);
    }

    #[test]
    fn vwap_leans_toward_the_heavily_traded_bar() {
        // A tiny bar at 10 and a huge one at 20: VWAP must sit near 20.
        let rows = [
            (10.0, 10.0, 10.0, 10.0, 1.0),
            (20.0, 20.0, 20.0, 20.0, 999.0),
        ];
        let value = vwap(&candles(&rows)).pop().flatten().unwrap();
        assert!(value > 19.9, "VWAP should follow the volume: {value}");
    }

    #[test]
    fn vwap_falls_back_to_typical_price_without_volume() {
        let rows = vec![(10.0, 12.0, 8.0, 10.0, 0.0); 3];
        assert_close(vwap(&candles(&rows)).pop().flatten(), 10.0);
    }

    #[test]
    fn obv_adds_on_up_closes_and_subtracts_on_down_closes() {
        let rows = [
            (10.0, 10.0, 10.0, 10.0, 100.0),
            (10.0, 11.0, 10.0, 11.0, 200.0),
            (11.0, 11.0, 9.0, 9.0, 300.0),
            (9.0, 9.0, 9.0, 9.0, 400.0),
        ];
        let balance = obv(&candles(&rows));
        assert_close(balance[0], 0.0);
        assert_close(balance[1], 200.0);
        assert_close(balance[2], -100.0);
        // An unchanged close moves nothing.
        assert_close(balance[3], -100.0);
    }

    #[test]
    fn volume_surge_measures_against_the_bars_before_it() {
        let mut rows = vec![(10.0, 10.0, 10.0, 10.0, 1_000.0); 21];
        rows[20] = (10.0, 10.0, 10.0, 10.0, 5_000.0);
        let surge = volume_surge(&candles(&rows), 20);
        assert_close(surge[20], 5.0);
    }

    #[test]
    fn a_spike_does_not_dilute_its_own_baseline() {
        // Were the spike included in its own average, the ratio would come out
        // near 3.3 instead of 5.
        let mut rows = vec![(10.0, 10.0, 10.0, 10.0, 1_000.0); 21];
        rows[20] = (10.0, 10.0, 10.0, 10.0, 5_000.0);
        let surge = volume_surge(&candles(&rows), 20).pop().flatten().unwrap();
        assert!(surge > 4.99);
    }
}
