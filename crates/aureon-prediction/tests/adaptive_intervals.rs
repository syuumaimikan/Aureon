//! The prediction interval has to respond to the market it was measured in.
//!
//! This is the property the statistical model was added for. Every other
//! member of the ensemble sizes its band from a hand-tuned constant scaled by
//! a confidence score, which produces a band the same shape in a dead-calm
//! market and a crash. A reader has no way to tell those apart from the
//! picture, and the calm one looks exactly as trustworthy as the violent one.
//!
//! These tests run the same forecast over two synthetic histories that differ
//! only in how much the price has been moving, and require the band to be
//! visibly wider in the volatile one.

use aureon_core::{decimal_to_f64, AssetClass, Candle, InstrumentId, PredictionInterval};
use aureon_prediction::{
    prediction_for_model_from_comparison, MultiModelPredictor, PredictionInput, PredictionModelKey,
    StatisticalPredictor,
};
use aureon_regime::RegimeDetector;
use chrono::{Duration, TimeZone, Utc};
use rust_decimal::Decimal;

fn decimal(value: f64) -> Decimal {
    Decimal::from_f64_retain(value)
        .unwrap_or_default()
        .round_dp(8)
}

/// A price path whose per-bar moves are `scale` in size.
///
/// Deterministic, so a failure is reproducible rather than a flake.
fn history(bars: usize, scale: f64, seed: u64) -> Vec<Candle> {
    let start = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
    let mut state = seed;
    let mut price = 100.0;

    (0..bars)
        .map(|index| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let draw = ((state >> 33) as f64 / (1u64 << 30) as f64) - 1.0;
            let open = price;
            price *= 1.0 + draw * scale;
            Candle {
                timestamp: start + Duration::days(index as i64),
                open: decimal(open),
                high: decimal(open.max(price) * (1.0 + scale * 0.3)),
                low: decimal(open.min(price) * (1.0 - scale * 0.3)),
                close: decimal(price),
                volume: decimal(1_000.0),
            }
        })
        .collect()
}

fn input(candles: Vec<Candle>) -> PredictionInput {
    let regime = RegimeDetector::detect(&candles);
    PredictionInput {
        instrument: InstrumentId::new("TEST", AssetClass::Stock),
        candles,
        // Five daily bars ahead.
        horizon_minutes: 60 * 24 * 5,
        regime,
    }
}

/// The width of a prediction's interval, as a fraction.
fn width(interval: &PredictionInterval) -> f64 {
    decimal_to_f64(&interval.upper_bound) - decimal_to_f64(&interval.lower_bound)
}

#[test]
fn the_statistical_model_widens_its_band_in_a_volatile_market() {
    let calm = StatisticalPredictor::predict(input(history(400, 0.002, 1)));
    let violent = StatisticalPredictor::predict(input(history(400, 0.05, 1)));

    let calm_width = width(&calm.interval);
    let violent_width = width(&violent.interval);

    assert!(
        violent_width > calm_width * 5.0,
        "a 25x more volatile market produced a band only {:.1}x wider \
         ({calm_width:.5} -> {violent_width:.5})",
        violent_width / calm_width
    );
}

#[test]
fn the_band_is_stated_at_the_confidence_level_it_was_computed_for() {
    // 1.645 sigma is the 90% two-sided band. Reporting it as 95% would
    // overstate coverage by five points on every forecast.
    let prediction = StatisticalPredictor::predict(input(history(400, 0.01, 2)));
    assert_eq!(prediction.interval.confidence_level, 0.90);
}

#[test]
fn the_ensemble_band_also_responds_to_measured_volatility() {
    // The statistical model is one member of five; the ensemble's own band
    // has to inherit the sensitivity rather than average it away.
    let calm = MultiModelPredictor::compare(input(history(400, 0.002, 3)));
    let violent = MultiModelPredictor::compare(input(history(400, 0.05, 3)));

    let calm_width = width(&calm.ensemble_prediction.interval);
    let violent_width = width(&violent.ensemble_prediction.interval);

    assert!(
        violent_width > calm_width * 2.0,
        "ensemble band barely moved: {calm_width:.5} -> {violent_width:.5}"
    );
}

#[test]
fn a_longer_horizon_widens_the_band_sublinearly() {
    // Variances add; standard deviations do not. A band that grew linearly
    // with the horizon would be roughly three times too wide at ten bars.
    let candles = history(400, 0.015, 4);

    let one_bar = StatisticalPredictor::horizon_volatility(&candles, 1).unwrap();
    let ten_bars = StatisticalPredictor::horizon_volatility(&candles, 10).unwrap();

    let ratio = ten_bars / one_bar;
    assert!(
        (2.0..5.0).contains(&ratio),
        "ten bars was {ratio:.2}x one bar; the square-root rule gives about 3.16"
    );
}

#[test]
fn a_short_history_falls_back_rather_than_fitting_noise() {
    // Below the minimum there is nothing to fit, and the model must say so
    // through its confidence rather than produce a band that looks measured.
    let thin = StatisticalPredictor::predict(input(history(40, 0.01, 5)));
    let full = StatisticalPredictor::predict(input(history(400, 0.01, 5)));

    assert!(
        thin.confidence_score < full.confidence_score,
        "a 40-bar fit was as confident as a 400-bar one"
    );
    assert!(StatisticalPredictor::horizon_volatility(&history(40, 0.01, 5), 5).is_none());
}

#[test]
fn the_statistical_model_is_selectable_on_its_own() {
    // It is offered in the model picker, so asking for it by name has to
    // return its forecast rather than the ensemble's.
    let comparison = MultiModelPredictor::compare(input(history(400, 0.01, 6)));
    let chosen = prediction_for_model_from_comparison(&comparison, PredictionModelKey::Statistical);
    assert_eq!(chosen.model_version, "statistical-v1");
}

#[test]
fn the_mean_forecast_stays_modest_however_the_series_trends() {
    // An AR fit that produced a large mean would be describing a pattern that
    // should not survive in a liquid market. The damping is what keeps the
    // statistical member from becoming the loudest voice in the ensemble on
    // the strength of having overfitted.
    let start = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
    // A relentless one-way ramp: the most favourable case an AR fit could get.
    let candles: Vec<Candle> = (0..400)
        .map(|index| {
            let price = 100.0 * 1.004f64.powi(index);
            Candle {
                timestamp: start + Duration::days(index as i64),
                open: decimal(price / 1.004),
                high: decimal(price * 1.001),
                low: decimal(price / 1.005),
                close: decimal(price),
                volume: decimal(1_000.0),
            }
        })
        .collect();

    let prediction = StatisticalPredictor::predict(input(candles));
    let mean = decimal_to_f64(&prediction.expected_return);
    assert!(mean.abs() <= 0.10, "the damping clamp did not hold: {mean}");
}
