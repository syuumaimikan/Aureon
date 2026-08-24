//! Turning candles into supervised learning examples.
//!
//! This module is where look-ahead bias would creep in, so the rule is stated
//! once and enforced by construction: **the features for a sample at bar `t`
//! are computed only from bars `0..=t`, and the target is the return from `t`
//! to `t + horizon`.** Nothing in a feature vector may be derived from a bar
//! at or after the target window.
//!
//! Normalization statistics are deliberately *not* computed here. Scaling a
//! whole dataset before splitting it leaks the test period's distribution into
//! training; see [`crate::dataset`], which fits the scaler on the training
//! split alone.

use aureon_core::{decimal_to_f64, Candle};
use serde::{Deserialize, Serialize};

/// How many trailing log returns go into a feature vector.
pub const RETURN_WINDOW: usize = 24;

/// Number of engineered features appended after the return window.
pub const ENGINEERED_FEATURES: usize = 6;

/// Total input width of the model.
pub const FEATURE_DIM: usize = RETURN_WINDOW + ENGINEERED_FEATURES;

/// Bars of history needed before the first sample can be built.
///
/// The longest lookback is the 20-period SMA plus the return window, plus one
/// bar to form the first return.
pub const MIN_HISTORY: usize = RETURN_WINDOW + 21;

/// Human-readable name for every column of a feature vector, in order.
///
/// Exported alongside a dataset so a CSV is self-describing, and used by the
/// evaluation report to name the inputs a model was fitted on.
pub fn feature_names() -> Vec<String> {
    // `log_return_t-0` is the bar the sample ends on; `t-23` is the oldest in
    // the window.
    let mut names: Vec<String> = (0..RETURN_WINDOW)
        .map(|offset| format!("log_return_t-{}", RETURN_WINDOW - offset - 1))
        .collect();

    names.extend(
        [
            "return_volatility",
            "rsi_14_centered",
            "sma_20_distance",
            "sma_5_distance",
            "volume_ratio_5_20",
            "range_position_14",
        ]
        .iter()
        .map(|name| name.to_string()),
    );

    debug_assert_eq!(names.len(), FEATURE_DIM);
    names
}

/// One supervised example.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Index of the bar the features end on.
    pub index: usize,
    pub features: Vec<f64>,
    /// Log return from `index` to `index + horizon`.
    pub target: f64,
}

/// Build every valid sample from a candle series.
///
/// Returns an empty vector when there is not enough history — a short series
/// producing a handful of samples would train a model that looks trained but
/// has learned nothing.
pub fn build_samples(candles: &[Candle], horizon: usize) -> Vec<Sample> {
    if horizon == 0 || candles.len() < MIN_HISTORY + horizon + 1 {
        return Vec::new();
    }

    let closes: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.close))
        .collect();
    let highs: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.high))
        .collect();
    let lows: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.low))
        .collect();
    let volumes: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.volume))
        .collect();

    let mut samples = Vec::new();
    // Stop `horizon` bars before the end: any later bar has no target yet.
    let last_index = candles.len() - horizon - 1;

    for index in MIN_HISTORY..=last_index {
        let Some(features) = feature_vector(&closes, &highs, &lows, &volumes, index) else {
            continue;
        };

        let current = closes[index];
        let future = closes[index + horizon];
        if current <= 0.0 || future <= 0.0 {
            continue;
        }

        samples.push(Sample {
            index,
            features,
            target: (future / current).ln(),
        });
    }

    samples
}

/// Features for the most recent bar, for inference.
///
/// Uses the same code path as training so a deployed model never sees a
/// differently-shaped input than it was fitted on.
pub fn latest_feature_vector(candles: &[Candle]) -> Option<Vec<f64>> {
    if candles.len() < MIN_HISTORY + 1 {
        return None;
    }

    let closes: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.close))
        .collect();
    let highs: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.high))
        .collect();
    let lows: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.low))
        .collect();
    let volumes: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.volume))
        .collect();

    feature_vector(&closes, &highs, &lows, &volumes, candles.len() - 1)
}

/// Compute one feature vector ending at `index`, inclusive.
fn feature_vector(
    closes: &[f64],
    highs: &[f64],
    lows: &[f64],
    volumes: &[f64],
    index: usize,
) -> Option<Vec<f64>> {
    if index < MIN_HISTORY || index >= closes.len() {
        return None;
    }

    let mut features = Vec::with_capacity(FEATURE_DIM);

    // Trailing log returns, oldest first.
    for offset in (0..RETURN_WINDOW).rev() {
        let current = closes[index - offset];
        let previous = closes[index - offset - 1];
        features.push(safe_log_return(previous, current));
    }

    let returns: Vec<f64> = features.clone();
    let volatility = standard_deviation(&returns);

    // Scale-free features only: a model trained on a $300 stock must transfer
    // to a $78,000 coin, so nothing here may be an absolute price.
    features.push(volatility);
    features.push(rsi(closes, index, 14) / 100.0 - 0.5);
    features.push(sma_distance(closes, index, 20));
    features.push(sma_distance(closes, index, 5));
    features.push(volume_ratio(volumes, index, 5, 20));
    features.push(range_position(highs, lows, closes, index, 14));

    debug_assert_eq!(features.len(), FEATURE_DIM);
    if features.iter().any(|value| !value.is_finite()) {
        return None;
    }

    Some(features)
}

fn safe_log_return(previous: f64, current: f64) -> f64 {
    if previous <= 0.0 || current <= 0.0 {
        0.0
    } else {
        (current / previous).ln()
    }
}

fn standard_deviation(values: &[f64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    (values
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / (values.len() - 1) as f64)
        .sqrt()
}

/// Wilder-style RSI over the `period` bars ending at `index`.
fn rsi(closes: &[f64], index: usize, period: usize) -> f64 {
    if index < period {
        return 50.0;
    }

    let mut gains = 0.0;
    let mut losses = 0.0;
    for offset in 0..period {
        let change = closes[index - offset] - closes[index - offset - 1];
        if change > 0.0 {
            gains += change;
        } else {
            losses -= change;
        }
    }

    if losses <= f64::EPSILON {
        return if gains > 0.0 { 100.0 } else { 50.0 };
    }

    let relative_strength = (gains / period as f64) / (losses / period as f64);
    100.0 - 100.0 / (1.0 + relative_strength)
}

/// Distance from the trailing simple moving average, as a fraction.
fn sma_distance(closes: &[f64], index: usize, period: usize) -> f64 {
    if index + 1 < period {
        return 0.0;
    }
    let window = &closes[index + 1 - period..=index];
    let average = window.iter().sum::<f64>() / period as f64;
    if average.abs() < f64::EPSILON {
        0.0
    } else {
        (closes[index] - average) / average
    }
}

/// Recent volume against its longer baseline, centred on zero.
fn volume_ratio(volumes: &[f64], index: usize, recent: usize, baseline: usize) -> f64 {
    if index + 1 < baseline {
        return 0.0;
    }
    let recent_window = &volumes[index + 1 - recent..=index];
    let baseline_window = &volumes[index + 1 - baseline..=index];
    let recent_average = recent_window.iter().sum::<f64>() / recent as f64;
    let baseline_average = baseline_window.iter().sum::<f64>() / baseline as f64;

    if baseline_average.abs() < f64::EPSILON {
        0.0
    } else {
        (recent_average / baseline_average - 1.0).clamp(-3.0, 3.0)
    }
}

/// Where the close sits inside the recent high-low range: -0.5 at the low,
/// +0.5 at the high.
fn range_position(
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    index: usize,
    period: usize,
) -> f64 {
    if index + 1 < period {
        return 0.0;
    }
    let high = highs[index + 1 - period..=index]
        .iter()
        .copied()
        .fold(f64::MIN, f64::max);
    let low = lows[index + 1 - period..=index]
        .iter()
        .copied()
        .fold(f64::MAX, f64::min);

    if (high - low).abs() < f64::EPSILON {
        0.0
    } else {
        (closes[index] - low) / (high - low) - 0.5
    }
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
                let decimal = |value: f64| Decimal::from_str_exact(&format!("{value:.6}")).unwrap();
                Candle {
                    timestamp: now + Duration::minutes(index as i64),
                    open: decimal(*price),
                    high: decimal(price * 1.01),
                    low: decimal(price * 0.99),
                    close: decimal(*price),
                    volume: decimal(1_000.0 + index as f64),
                }
            })
            .collect()
    }

    fn rising_series(count: usize) -> Vec<Candle> {
        candles(
            &(0..count)
                .map(|index| 100.0 * 1.002f64.powi(index as i32))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn feature_vectors_have_the_declared_width() {
        let samples = build_samples(&rising_series(200), 5);
        assert!(!samples.is_empty());
        for sample in &samples {
            assert_eq!(sample.features.len(), FEATURE_DIM);
        }
    }

    #[test]
    fn refuses_series_that_are_too_short() {
        assert!(build_samples(&rising_series(MIN_HISTORY), 5).is_empty());
    }

    #[test]
    fn target_is_the_forward_return() {
        let series = rising_series(200);
        let samples = build_samples(&series, 5);
        let sample = &samples[0];

        let current = decimal_to_f64(&series[sample.index].close);
        let future = decimal_to_f64(&series[sample.index + 5].close);
        assert!((sample.target - (future / current).ln()).abs() < 1e-9);
    }

    #[test]
    fn no_sample_reaches_past_the_end_of_the_series() {
        let series = rising_series(200);
        let horizon = 8;
        let samples = build_samples(&series, horizon);
        let last = samples.last().expect("should produce samples");

        assert!(
            last.index + horizon <= series.len() - 1,
            "sample at {} would need bar {}, series has {}",
            last.index,
            last.index + horizon,
            series.len()
        );
    }

    #[test]
    fn features_ignore_bars_after_their_index() {
        // Two series identical up to bar 150, then wildly divergent. Every
        // sample ending at or before 150 must be byte-identical.
        let mut base: Vec<f64> = (0..220).map(|i| 100.0 + i as f64 * 0.5).collect();
        let mut tampered = base.clone();
        for value in tampered.iter_mut().skip(160) {
            *value *= 3.0;
        }
        base.truncate(220);

        let original = build_samples(&candles(&base), 5);
        let modified = build_samples(&candles(&tampered), 5);

        for (left, right) in original.iter().zip(modified.iter()) {
            if left.index > 150 {
                break;
            }
            assert_eq!(
                left.features, right.features,
                "features at bar {} changed when a later bar changed",
                left.index
            );
        }
    }

    #[test]
    fn features_are_scale_free() {
        // The same shape at a different price level must yield the same
        // features, or a model fitted on equities cannot transfer to crypto.
        let cheap: Vec<f64> = (0..200).map(|i| 10.0 * 1.003f64.powi(i)).collect();
        let expensive: Vec<f64> = cheap.iter().map(|price| price * 5_000.0).collect();

        let cheap_samples = build_samples(&candles(&cheap), 5);
        let expensive_samples = build_samples(&candles(&expensive), 5);

        // The fixture quantizes prices to six decimals, so the two series are
        // not exactly proportional; the tolerance reflects that rounding, not
        // slack in the feature code.
        for (left, right) in cheap_samples.iter().zip(expensive_samples.iter()) {
            for (a, b) in left.features.iter().zip(right.features.iter()) {
                let scale = a.abs().max(b.abs()).max(1.0);
                assert!(
                    (a - b).abs() / scale < 1e-5,
                    "feature differed across price scale: {a} vs {b}"
                );
            }
        }
    }

    #[test]
    fn rsi_is_high_for_an_uptrend() {
        let closes: Vec<f64> = (0..60).map(|i| 100.0 + i as f64).collect();
        assert!(rsi(&closes, 50, 14) > 95.0);
    }

    #[test]
    fn rsi_is_low_for_a_downtrend() {
        let closes: Vec<f64> = (0..60).map(|i| 200.0 - i as f64).collect();
        assert!(rsi(&closes, 50, 14) < 5.0);
    }

    #[test]
    fn range_position_is_positive_at_the_top_of_the_range() {
        let closes: Vec<f64> = (0..60).map(|i| 100.0 + i as f64).collect();
        let highs: Vec<f64> = closes.iter().map(|price| price * 1.001).collect();
        let lows: Vec<f64> = closes.iter().map(|price| price * 0.999).collect();
        assert!(range_position(&highs, &lows, &closes, 50, 14) > 0.3);
    }

    #[test]
    fn all_features_are_finite() {
        // Flat prices and zero volume are the degenerate cases that produce
        // NaN if a divisor is not guarded.
        let flat = candles(&vec![100.0; 200]);
        let samples = build_samples(&flat, 5);
        for sample in samples {
            assert!(sample.features.iter().all(|value| value.is_finite()));
            assert!(sample.target.is_finite());
        }
    }

    #[test]
    fn inference_features_match_training_features() {
        let series = rising_series(200);
        let samples = build_samples(&series, 5);
        let last_trainable = samples.last().unwrap();

        // Truncate so the final bar is the one the last sample ends on.
        let truncated = &series[..=last_trainable.index];
        let inference = latest_feature_vector(truncated).expect("should build");

        assert_eq!(inference, last_trainable.features);
    }

    #[test]
    fn feature_names_match_the_vector_width() {
        assert_eq!(feature_names().len(), FEATURE_DIM);
    }

    #[test]
    fn feature_names_are_unique() {
        let names = feature_names();
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "duplicate feature name");
    }

    #[test]
    fn the_last_return_column_is_the_most_recent_bar() {
        assert_eq!(feature_names()[RETURN_WINDOW - 1], "log_return_t-0");
    }
}
