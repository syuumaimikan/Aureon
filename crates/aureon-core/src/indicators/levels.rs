//! Fibonacci retracement levels.

use serde::{Deserialize, Serialize};

use crate::{decimal_to_f64, Candle};

/// One retracement line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FibonacciLevel {
    /// The ratio, as a fraction: `0.618` for the 61.8% line.
    pub ratio: f64,
    /// Where that ratio falls in price terms.
    pub price: f64,
    /// A display label — `"61.8%"`.
    pub label: String,
}

/// A retracement grid over one swing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FibonacciLevels {
    /// The swing high the grid was measured from.
    pub swing_high: f64,
    /// The swing low the grid was measured from.
    pub swing_low: f64,
    /// True when the low came before the high, so the swing was upward and
    /// the retracements are drawn downward from the high.
    pub upward: bool,
    pub levels: Vec<FibonacciLevel>,
}

/// The ratios drawn by default: the three classic retracements plus the
/// half-way line (not a Fibonacci ratio, but universally drawn) and the two
/// ends of the swing.
const RATIOS: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];

/// Fibonacci retracements over the swing found in the last `lookback` bars.
///
/// The swing's *direction* is taken from which extreme came first, and it
/// decides which end the retracements hang from. Drawing them from the wrong
/// end mirrors every level about the midpoint, which is the difference
/// between a support grid and a resistance one.
pub fn fibonacci_retracement(candles: &[Candle], lookback: usize) -> Option<FibonacciLevels> {
    if candles.is_empty() {
        return None;
    }
    let start = candles.len().saturating_sub(lookback.max(2));
    let window = &candles[start..];
    if window.len() < 2 {
        return None;
    }

    let mut high_index = 0;
    let mut low_index = 0;
    let mut swing_high = f64::MIN;
    let mut swing_low = f64::MAX;
    for (index, candle) in window.iter().enumerate() {
        let high = decimal_to_f64(&candle.high);
        let low = decimal_to_f64(&candle.low);
        if high > swing_high {
            swing_high = high;
            high_index = index;
        }
        if low < swing_low {
            swing_low = low;
            low_index = index;
        }
    }

    let span = swing_high - swing_low;
    if span.abs() < f64::EPSILON {
        return None;
    }

    let upward = low_index < high_index;
    let levels = RATIOS
        .iter()
        .map(|ratio| FibonacciLevel {
            ratio: *ratio,
            // Upward swing: 0% is the high, 100% the low it retraces toward.
            // Downward swing: mirrored.
            price: if upward {
                swing_high - span * ratio
            } else {
                swing_low + span * ratio
            },
            label: format!("{:.1}%", ratio * 100.0),
        })
        .collect();

    Some(FibonacciLevels {
        swing_high,
        swing_low,
        upward,
        levels,
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::from_closes;
    use super::fibonacci_retracement;

    #[test]
    fn an_upward_swing_hangs_its_levels_from_the_high() {
        let bars = from_closes(
            &(0..50)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let grid = fibonacci_retracement(&bars, 50).unwrap();
        assert!(grid.upward);

        let span = grid.swing_high - grid.swing_low;
        let level = grid
            .levels
            .iter()
            .find(|level| (level.ratio - 0.618).abs() < 1e-9)
            .unwrap();
        assert!((level.price - (grid.swing_high - span * 0.618)).abs() < 1e-6);
        // 61.8% of an up swing sits below the midpoint of the range.
        assert!(level.price < (grid.swing_high + grid.swing_low) / 2.0);
    }

    #[test]
    fn a_downward_swing_mirrors_the_grid() {
        let bars = from_closes(
            &(0..50)
                .map(|index| 150.0 - index as f64)
                .collect::<Vec<_>>(),
        );
        let grid = fibonacci_retracement(&bars, 50).unwrap();
        assert!(!grid.upward);

        let span = grid.swing_high - grid.swing_low;
        let level = grid
            .levels
            .iter()
            .find(|level| (level.ratio - 0.618).abs() < 1e-9)
            .unwrap();
        assert!((level.price - (grid.swing_low + span * 0.618)).abs() < 1e-6);
        assert!(level.price > (grid.swing_high + grid.swing_low) / 2.0);
    }

    #[test]
    fn the_grid_ends_are_the_swing_ends() {
        let bars = from_closes(
            &(0..50)
                .map(|index| 100.0 + index as f64)
                .collect::<Vec<_>>(),
        );
        let grid = fibonacci_retracement(&bars, 50).unwrap();
        let zero = grid.levels.first().unwrap();
        let hundred = grid.levels.last().unwrap();
        assert!((zero.price - grid.swing_high).abs() < 1e-6);
        assert!((hundred.price - grid.swing_low).abs() < 1e-6);
    }

    #[test]
    fn a_flat_series_has_no_swing_to_measure() {
        let bars = from_closes(&[100.0; 30]);
        // from_closes gives every bar the same +-0.5 span, so there is a range
        // but no trend; a genuinely zero-span series returns nothing.
        let flat = super::super::test_support::candles(&vec![(1.0, 1.0, 1.0, 1.0, 1.0); 10]);
        assert!(fibonacci_retracement(&flat, 10).is_none());
        assert!(fibonacci_retracement(&bars, 30).is_some());
    }

    #[test]
    fn an_empty_series_returns_nothing() {
        assert!(fibonacci_retracement(&[], 30).is_none());
    }
}
