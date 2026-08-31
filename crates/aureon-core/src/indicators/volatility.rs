//! Volatility indicators: ATR, Bollinger bands and Keltner channels.

use serde::{Deserialize, Serialize};

use super::{
    rolling_mean, rolling_std, trend::ema, true_ranges, wilder_smooth, PriceSource, Series,
};
use crate::Candle;

/// A middle line with a band either side of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BandSeries {
    pub upper: Series,
    pub middle: Series,
    pub lower: Series,
    /// `(upper - lower) / middle` — the band's width relative to price, which
    /// is what a squeeze rule actually compares. Kept here so every caller
    /// computes it the same way.
    pub width: Series,
}

impl BandSeries {
    /// Where price sits across the band: 0 at the lower edge, 1 at the upper.
    ///
    /// Outside the band the value runs past 0 or 1 rather than clamping —
    /// "how far outside" is the interesting part of a breakout.
    pub fn position_of(&self, index: usize, price: f64) -> Option<f64> {
        let upper = (*self.upper.get(index)?)?;
        let lower = (*self.lower.get(index)?)?;
        if (upper - lower).abs() < f64::EPSILON {
            return Some(0.5);
        }
        Some((price - lower) / (upper - lower))
    }
}

/// Average True Range, Wilder-smoothed.
pub fn atr(candles: &[Candle], period: usize) -> Series {
    wilder_smooth(&true_ranges(candles), period)
}

/// Bollinger Bands: a simple moving average with `multiplier` standard
/// deviations either side.
pub fn bollinger_bands(
    candles: &[Candle],
    period: usize,
    multiplier: f64,
    source: PriceSource,
) -> BandSeries {
    let values = source.extract(candles);
    let middle = rolling_mean(&values, period);
    let deviation = rolling_std(&values, period);
    assemble(&middle, &deviation, multiplier)
}

/// Keltner Channels: an EMA with `multiplier` ATRs either side.
///
/// Bollinger reacts to the dispersion of closes; Keltner to the size of the
/// bars. Bollinger bands narrowing inside Keltner's is the squeeze setup, and
/// having both here lets a rule express that without two definitions of "band".
pub fn keltner_channels(candles: &[Candle], period: usize, multiplier: f64) -> BandSeries {
    let closes = PriceSource::Close.extract(candles);
    let middle = ema(&closes, period);
    let range = atr(candles, period);
    assemble(&middle, &range, multiplier)
}

fn assemble(middle: &Series, spread: &Series, multiplier: f64) -> BandSeries {
    let mut upper = vec![None; middle.len()];
    let mut lower = vec![None; middle.len()];
    let mut width = vec![None; middle.len()];

    for index in 0..middle.len() {
        let (Some(centre), Some(spread)) = (middle[index], spread[index]) else {
            continue;
        };
        let offset = spread * multiplier;
        upper[index] = Some(centre + offset);
        lower[index] = Some(centre - offset);
        if centre.abs() > f64::EPSILON {
            width[index] = Some(2.0 * offset / centre);
        }
    }

    BandSeries {
        upper,
        middle: middle.clone(),
        lower,
        width,
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{assert_close, candles, from_closes};
    use super::{atr, bollinger_bands, keltner_channels, PriceSource};

    #[test]
    fn atr_of_identical_bars_is_that_bar_range() {
        let rows = vec![(10.0, 12.0, 8.0, 10.0, 100.0); 30];
        assert_close(atr(&candles(&rows), 14).pop().flatten(), 4.0);
    }

    #[test]
    fn atr_counts_a_gap_as_range() {
        // Two bars with a 20-point gap between them: true range must span the
        // gap, not just the second bar's own 2-point high-low.
        let rows = [
            (10.0, 11.0, 9.0, 10.0, 100.0),
            (30.0, 31.0, 29.0, 30.0, 100.0),
        ];
        let ranges = atr(&candles(&rows), 2);
        assert_close(ranges[1], (2.0 + 21.0) / 2.0);
    }

    #[test]
    fn bollinger_bands_collapse_onto_a_flat_price() {
        let rows = vec![(10.0, 10.0, 10.0, 10.0, 100.0); 30];
        let bands = bollinger_bands(&candles(&rows), 20, 2.0, PriceSource::Close);
        let last = bands.upper.len() - 1;
        assert_close(bands.upper[last], 10.0);
        assert_close(bands.lower[last], 10.0);
        assert_close(bands.width[last], 0.0);
    }

    #[test]
    fn bollinger_bands_straddle_the_average() {
        let bars = from_closes(
            &(0..60)
                .map(|index| 100.0 + (index as f64 * 0.4).sin() * 5.0)
                .collect::<Vec<_>>(),
        );
        let bands = bollinger_bands(&bars, 20, 2.0, PriceSource::Close);
        let last = bands.upper.len() - 1;
        assert!(bands.upper[last].unwrap() > bands.middle[last].unwrap());
        assert!(bands.middle[last].unwrap() > bands.lower[last].unwrap());
    }

    #[test]
    fn band_position_reports_where_price_sits() {
        let bars = from_closes(
            &(0..60)
                .map(|index| 100.0 + (index as f64 * 0.4).sin() * 5.0)
                .collect::<Vec<_>>(),
        );
        let bands = bollinger_bands(&bars, 20, 2.0, PriceSource::Close);
        let last = bands.upper.len() - 1;
        let middle = bands.middle[last].unwrap();
        assert_close(bands.position_of(last, middle), 0.5);
        // Above the upper edge reads past 1 rather than clamping.
        let upper = bands.upper[last].unwrap();
        assert!(bands.position_of(last, upper + 1.0).unwrap() > 1.0);
    }

    #[test]
    fn keltner_widens_with_bar_size_where_bollinger_does_not() {
        // Closes are identical; the second set simply has much taller bars.
        let closes: Vec<f64> = (0..40).map(|index| 100.0 + (index % 3) as f64).collect();
        let tight: Vec<(f64, f64, f64, f64, f64)> = closes
            .iter()
            .map(|close| (*close, close + 0.2, close - 0.2, *close, 100.0))
            .collect();
        let wide: Vec<(f64, f64, f64, f64, f64)> = closes
            .iter()
            .map(|close| (*close, close + 5.0, close - 5.0, *close, 100.0))
            .collect();

        let tight_width = keltner_channels(&candles(&tight), 20, 2.0)
            .width
            .last()
            .copied()
            .flatten()
            .unwrap();
        let wide_width = keltner_channels(&candles(&wide), 20, 2.0)
            .width
            .last()
            .copied()
            .flatten()
            .unwrap();
        assert!(wide_width > tight_width * 5.0);

        let tight_bollinger = bollinger_bands(&candles(&tight), 20, 2.0, PriceSource::Close)
            .width
            .last()
            .copied()
            .flatten()
            .unwrap();
        let wide_bollinger = bollinger_bands(&candles(&wide), 20, 2.0, PriceSource::Close)
            .width
            .last()
            .copied()
            .flatten()
            .unwrap();
        assert!((tight_bollinger - wide_bollinger).abs() < 1e-9);
    }
}
