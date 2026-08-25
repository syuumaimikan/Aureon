//! Keeping score: what the model said, what actually happened.
//!
//! # Why this exists
//!
//! "The AI gets better over time" is a claim, and without a record it is an
//! unfalsifiable one. Every forecast this platform serves states a direction
//! probability, an expected return and an interval — all of which are
//! checkable once the horizon closes. Nothing else in Aureon is allowed to
//! assert a number it cannot show its working for, and a model's own accuracy
//! should be held to that same standard.
//!
//! # Accuracy is the least interesting number here
//!
//! A model that says "60% bullish" on everything can be right 60% of the time
//! and still be useless, because its confidence carries no information. What
//! matters is *calibration*: when it says 80%, does it happen 80% of the
//! time? A well-calibrated model that is right 55% of the time is worth more
//! than an overconfident one that is right 65%, because you can size against
//! the first and not the second.
//!
//! So this records the Brier score and a calibration curve alongside the hit
//! rate, and the UI is expected to show all three.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// Which way a forecast pointed, and which way it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    /// Neither, by the flat band below.
    Flat,
}

/// How small a move counts as no move.
///
/// Without a band, a 0.01% drift would be scored as a directional call and
/// the hit rate would be noise. A quarter of a percent is small enough to
/// catch real moves and large enough to exclude rounding.
pub const FLAT_BAND: f64 = 0.0025;

/// How sure a forecast must be before it counts as calling a direction.
///
/// Below this it is hedging, and a hit rate that includes hedges measures
/// luck. 55% is low enough to admit a genuine lean and high enough to
/// exclude 51/49.
pub const MIN_CALL: f64 = 0.55;

pub fn direction_of(return_fraction: f64) -> Direction {
    if return_fraction > FLAT_BAND {
        Direction::Up
    } else if return_fraction < -FLAT_BAND {
        Direction::Down
    } else {
        Direction::Flat
    }
}

/// One forecast, recorded when it was made.
///
/// Stored before the outcome is known, which is the whole point — a record
/// written afterwards could be written to flatter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedPrediction {
    pub id: String,
    pub symbol: String,
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
    pub timeframe: String,
    /// Which model produced it, so models can be compared rather than blurred.
    pub model: String,
    pub made_at: DateTime<Utc>,
    /// When the horizon closes and this becomes checkable.
    pub resolve_at: DateTime<Utc>,
    /// The price at the moment of the forecast. Without it there is nothing
    /// to measure the realised return against.
    pub reference_price: f64,
    pub probability_up: f64,
    pub probability_down: f64,
    pub expected_return: f64,
    pub confidence: f64,
    pub interval_low: f64,
    pub interval_high: f64,
    /// Filled in when the horizon closes. `None` means not yet checkable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
}

/// What actually happened.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub resolved_at: DateTime<Utc>,
    pub actual_price: f64,
    pub actual_return: f64,
    pub actual_direction: Direction,
    /// Whether the forecast's leading direction matched.
    pub direction_correct: bool,
    /// Whether the realised price landed inside the stated interval.
    ///
    /// A 95% interval that contains the outcome 60% of the time is not a 95%
    /// interval, and that is only visible if it is checked.
    pub within_interval: bool,
}

impl RecordedPrediction {
    /// The direction the forecast actually called.
    ///
    /// A call requires the leading probability to clear [`MIN_CALL`]. Stated
    /// as a threshold on the probability itself rather than as a margin
    /// between the two, because a margin puts a knife edge on a subtraction:
    /// `0.51 - 0.49` is `0.020000000000000018` in binary floating point, so a
    /// "margin greater than 0.02" rule silently counts 51/49 as a call.
    pub fn called(&self) -> Direction {
        if self.probability_up >= MIN_CALL {
            Direction::Up
        } else if self.probability_down >= MIN_CALL {
            Direction::Down
        } else {
            // Neither side is confident enough to be making a claim, and
            // scoring it as one would credit or blame the model for a coin
            // flip.
            Direction::Flat
        }
    }

    /// Score this forecast against a realised price.
    pub fn resolve(&self, actual_price: f64, at: DateTime<Utc>) -> Outcome {
        let actual_return = if self.reference_price > 0.0 {
            (actual_price - self.reference_price) / self.reference_price
        } else {
            0.0
        };
        let actual_direction = direction_of(actual_return);

        Outcome {
            resolved_at: at,
            actual_price,
            actual_return,
            actual_direction,
            direction_correct: self.called() == actual_direction,
            within_interval: actual_price >= self.interval_low
                && actual_price <= self.interval_high,
        }
    }

    /// The Brier score for the up-call, once resolved.
    ///
    /// Squared error between the stated probability and what happened, so 0
    /// is perfect and 0.25 is what a coin flip scores. Lower is better, and
    /// unlike accuracy it punishes confident mistakes more than tentative
    /// ones — which is exactly the behaviour worth measuring.
    pub fn brier(&self) -> Option<f64> {
        let outcome = self.outcome?;
        let happened = if outcome.actual_direction == Direction::Up {
            1.0
        } else {
            0.0
        };
        Some((self.probability_up - happened).powi(2))
    }
}

/// One bucket of the calibration curve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CalibrationBucket {
    /// Lower edge of the stated-probability band, e.g. 0.7 for 70–80%.
    pub lower: f64,
    pub upper: f64,
    pub predictions: usize,
    /// Mean probability the model stated in this bucket.
    pub mean_stated: f64,
    /// Fraction that actually went up.
    pub actual_rate: f64,
}

impl CalibrationBucket {
    /// How far off this bucket is. Positive means overconfident.
    pub fn gap(&self) -> f64 {
        self.mean_stated - self.actual_rate
    }
}

/// A model's record over some window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scorecard {
    pub model: String,
    /// Forecasts whose horizon has closed. The only ones that can be scored.
    pub resolved: usize,
    /// Forecasts still waiting. Reported so a nearly-empty scorecard is
    /// obviously young rather than apparently bad.
    pub pending: usize,
    /// `None` until there is enough to say anything. A hit rate over three
    /// forecasts is noise presented as a statistic.
    pub direction_accuracy: Option<f64>,
    pub brier_score: Option<f64>,
    /// How often the realised price landed inside the stated interval.
    pub interval_coverage: Option<f64>,
    /// Mean absolute difference between expected and realised return.
    pub mean_absolute_error: Option<f64>,
    pub calibration: Vec<CalibrationBucket>,
    /// Mean overconfidence across buckets. Positive means the model claims
    /// more certainty than it earns.
    pub calibration_error: Option<f64>,
}

/// Below this many resolved forecasts, no rate is reported.
///
/// A percentage over a handful of samples is noise wearing a statistic's
/// clothing, and the one place it would be read is a screen deciding whether
/// to trust the model.
pub const MIN_SAMPLE: usize = 20;

/// Build a scorecard from a model's resolved forecasts.
pub fn score(model: &str, predictions: &[RecordedPrediction]) -> Scorecard {
    let mine: Vec<&RecordedPrediction> = predictions
        .iter()
        .filter(|entry| entry.model == model)
        .collect();

    let resolved: Vec<&RecordedPrediction> = mine
        .iter()
        .copied()
        .filter(|entry| entry.outcome.is_some())
        .collect();
    let pending = mine.len() - resolved.len();

    if resolved.len() < MIN_SAMPLE {
        return Scorecard {
            model: model.to_string(),
            resolved: resolved.len(),
            pending,
            direction_accuracy: None,
            brier_score: None,
            interval_coverage: None,
            mean_absolute_error: None,
            calibration: Vec::new(),
            calibration_error: None,
        };
    }

    // Flat calls are excluded from the hit rate rather than counted as
    // wrong: declining to call a direction is not a failed prediction, and
    // scoring it as one would push a cautious model below a reckless one.
    let directional: Vec<&&RecordedPrediction> = resolved
        .iter()
        .filter(|entry| entry.called() != Direction::Flat)
        .collect();

    let direction_accuracy = if directional.is_empty() {
        None
    } else {
        Some(
            directional
                .iter()
                .filter(|entry| {
                    entry
                        .outcome
                        .map(|outcome| outcome.direction_correct)
                        .unwrap_or(false)
                })
                .count() as f64
                / directional.len() as f64,
        )
    };

    let briers: Vec<f64> = resolved.iter().filter_map(|entry| entry.brier()).collect();
    let brier_score = if briers.is_empty() {
        None
    } else {
        Some(briers.iter().sum::<f64>() / briers.len() as f64)
    };

    let coverage = resolved
        .iter()
        .filter_map(|entry| entry.outcome.map(|outcome| outcome.within_interval))
        .collect::<Vec<_>>();
    let interval_coverage = if coverage.is_empty() {
        None
    } else {
        Some(coverage.iter().filter(|hit| **hit).count() as f64 / coverage.len() as f64)
    };

    let errors: Vec<f64> = resolved
        .iter()
        .filter_map(|entry| {
            entry
                .outcome
                .map(|outcome| (entry.expected_return - outcome.actual_return).abs())
        })
        .collect();
    let mean_absolute_error = if errors.is_empty() {
        None
    } else {
        Some(errors.iter().sum::<f64>() / errors.len() as f64)
    };

    let calibration = calibrate(&resolved);
    let calibration_error = if calibration.is_empty() {
        None
    } else {
        // Weighted by bucket size, so a bucket holding three forecasts does
        // not count as much as one holding three hundred.
        let total: usize = calibration.iter().map(|bucket| bucket.predictions).sum();
        Some(
            calibration
                .iter()
                .map(|bucket| bucket.gap().abs() * bucket.predictions as f64)
                .sum::<f64>()
                / total.max(1) as f64,
        )
    };

    Scorecard {
        model: model.to_string(),
        resolved: resolved.len(),
        pending,
        direction_accuracy,
        brier_score,
        interval_coverage,
        mean_absolute_error,
        calibration,
        calibration_error,
    }
}

/// How wide each calibration band is.
const BUCKET_WIDTH: f64 = 0.1;

/// Below this many forecasts, a bucket is dropped rather than plotted.
///
/// A point on a calibration curve built from two samples reads as a wild
/// miss when it is really an absence of data.
const MIN_BUCKET: usize = 5;

fn calibrate(resolved: &[&RecordedPrediction]) -> Vec<CalibrationBucket> {
    let mut buckets: Vec<Vec<&RecordedPrediction>> = vec![Vec::new(); 10];

    for entry in resolved {
        let index = ((entry.probability_up / BUCKET_WIDTH) as usize).min(9);
        buckets[index].push(entry);
    }

    buckets
        .into_iter()
        .enumerate()
        .filter(|(_, entries)| entries.len() >= MIN_BUCKET)
        .map(|(index, entries)| {
            let count = entries.len() as f64;
            CalibrationBucket {
                lower: index as f64 * BUCKET_WIDTH,
                upper: (index as f64 + 1.0) * BUCKET_WIDTH,
                predictions: entries.len(),
                mean_stated: entries
                    .iter()
                    .map(|entry| entry.probability_up)
                    .sum::<f64>()
                    / count,
                actual_rate: entries
                    .iter()
                    .filter(|entry| {
                        entry
                            .outcome
                            .map(|outcome| outcome.actual_direction == Direction::Up)
                            .unwrap_or(false)
                    })
                    .count() as f64
                    / count,
            }
        })
        .collect()
}

/// How long a horizon in minutes takes to close.
pub fn resolve_at(made_at: DateTime<Utc>, horizon_minutes: u32) -> DateTime<Utc> {
    made_at + Duration::minutes(horizon_minutes.max(1) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prediction(probability_up: f64, expected: f64) -> RecordedPrediction {
        RecordedPrediction {
            id: "p".to_string(),
            symbol: "AAPL".to_string(),
            asset_class: "stock".to_string(),
            exchange: Some("NASDAQ".to_string()),
            timeframe: "d1".to_string(),
            model: "ensemble".to_string(),
            made_at: Utc::now() - Duration::days(2),
            resolve_at: Utc::now() - Duration::days(1),
            reference_price: 100.0,
            probability_up,
            probability_down: 1.0 - probability_up,
            expected_return: expected,
            confidence: 0.7,
            interval_low: 90.0,
            interval_high: 110.0,
            outcome: None,
        }
    }

    #[test]
    fn a_tiny_drift_is_not_scored_as_a_directional_move() {
        // Without a flat band, rounding noise becomes a hit rate.
        assert_eq!(direction_of(0.0001), Direction::Flat);
        assert_eq!(direction_of(-0.0001), Direction::Flat);
        assert_eq!(direction_of(0.02), Direction::Up);
        assert_eq!(direction_of(-0.02), Direction::Down);
    }

    #[test]
    fn a_forecast_that_barely_leans_is_not_treated_as_a_call() {
        // 51/49 is a coin flip. Crediting or blaming it would make the hit
        // rate measure luck.
        let mut entry = prediction(0.51, 0.0);
        entry.probability_down = 0.49;
        assert_eq!(entry.called(), Direction::Flat);

        // And the boundary is not a floating-point knife edge: 54/46 has a
        // margin well over any small threshold but is still a hedge.
        let mut hedged = prediction(0.54, 0.0);
        hedged.probability_down = 0.46;
        assert_eq!(hedged.called(), Direction::Flat);

        let mut confident = prediction(0.8, 0.05);
        confident.probability_down = 0.2;
        assert_eq!(confident.called(), Direction::Up);

        let mut bearish = prediction(0.2, -0.05);
        bearish.probability_down = 0.8;
        assert_eq!(bearish.called(), Direction::Down);
    }

    #[test]
    fn resolving_measures_the_return_against_the_price_at_the_time() {
        let entry = prediction(0.8, 0.05);
        let outcome = entry.resolve(110.0, Utc::now());

        assert!((outcome.actual_return - 0.1).abs() < 1e-9);
        assert_eq!(outcome.actual_direction, Direction::Up);
        assert!(outcome.direction_correct);
        assert!(outcome.within_interval);
    }

    #[test]
    fn a_price_outside_the_interval_is_recorded_as_such() {
        // A 95% interval that contains the outcome 60% of the time is not a
        // 95% interval, and that is only visible if it is checked.
        let entry = prediction(0.8, 0.05);
        let outcome = entry.resolve(140.0, Utc::now());
        assert!(!outcome.within_interval);
        assert!(outcome.direction_correct);
    }

    #[test]
    fn a_confident_mistake_scores_worse_than_a_tentative_one() {
        // The property that makes Brier worth reporting alongside accuracy.
        let mut bold = prediction(0.95, 0.05);
        bold.outcome = Some(bold.resolve(90.0, Utc::now()));

        let mut cautious = prediction(0.55, 0.01);
        cautious.outcome = Some(cautious.resolve(90.0, Utc::now()));

        assert!(bold.brier().unwrap() > cautious.brier().unwrap());
    }

    #[test]
    fn a_coin_flip_scores_a_quarter() {
        let mut entry = prediction(0.5, 0.0);
        entry.outcome = Some(entry.resolve(110.0, Utc::now()));
        assert!((entry.brier().unwrap() - 0.25).abs() < 1e-9);
    }

    #[test]
    fn no_rate_is_reported_from_a_handful_of_forecasts() {
        // A percentage over three samples is noise wearing a statistic's
        // clothing, and it would be read on a screen deciding whether to
        // trust the model.
        let mut entries = Vec::new();
        for _ in 0..5 {
            let mut entry = prediction(0.8, 0.05);
            entry.outcome = Some(entry.resolve(110.0, Utc::now()));
            entries.push(entry);
        }

        let card = score("ensemble", &entries);
        assert_eq!(card.resolved, 5);
        assert_eq!(card.direction_accuracy, None);
        assert_eq!(card.brier_score, None);
        assert!(card.calibration.is_empty());
    }

    #[test]
    fn a_young_scorecard_reports_how_many_are_still_waiting() {
        // So an empty one reads as young rather than as bad.
        let entries: Vec<RecordedPrediction> = (0..7).map(|_| prediction(0.8, 0.05)).collect();

        let card = score("ensemble", &entries);
        assert_eq!(card.resolved, 0);
        assert_eq!(card.pending, 7);
    }

    #[test]
    fn declining_to_call_a_direction_is_not_counted_as_a_wrong_call() {
        // Otherwise a cautious model ranks below a reckless one.
        let mut entries = Vec::new();
        for _ in 0..MIN_SAMPLE {
            let mut flat = prediction(0.5, 0.0);
            flat.probability_down = 0.5;
            // Went up, but the model never called a direction.
            flat.outcome = Some(flat.resolve(110.0, Utc::now()));
            entries.push(flat);
        }
        // One real call, and it is right.
        let mut called = prediction(0.9, 0.05);
        called.probability_down = 0.1;
        called.outcome = Some(called.resolve(110.0, Utc::now()));
        entries.push(called);

        let card = score("ensemble", &entries);
        assert_eq!(card.direction_accuracy, Some(1.0));
    }

    #[test]
    fn calibration_shows_an_overconfident_model_as_overconfident() {
        // The whole point. A model that says 90% and is right half the time
        // has a positive gap, and it is visible per bucket.
        let mut entries = Vec::new();
        for index in 0..40 {
            let mut entry = prediction(0.9, 0.05);
            entry.probability_down = 0.1;
            // Right half the time.
            let price = if index % 2 == 0 { 110.0 } else { 90.0 };
            entry.outcome = Some(entry.resolve(price, Utc::now()));
            entries.push(entry);
        }

        let card = score("ensemble", &entries);
        let bucket = card
            .calibration
            .iter()
            .find(|bucket| bucket.lower >= 0.85)
            .expect("a 0.9 bucket");

        assert!((bucket.mean_stated - 0.9).abs() < 1e-9);
        assert!((bucket.actual_rate - 0.5).abs() < 1e-9);
        assert!(bucket.gap() > 0.35, "gap was {}", bucket.gap());
        assert!(card.calibration_error.unwrap() > 0.35);
    }

    #[test]
    fn a_well_calibrated_model_reports_almost_no_error() {
        let mut entries = Vec::new();
        // Says 60%, is right 60% of the time.
        for index in 0..50 {
            let mut entry = prediction(0.6, 0.02);
            entry.probability_down = 0.4;
            let price = if index % 10 < 6 { 110.0 } else { 90.0 };
            entry.outcome = Some(entry.resolve(price, Utc::now()));
            entries.push(entry);
        }

        let card = score("ensemble", &entries);
        assert!(
            card.calibration_error.unwrap() < 0.05,
            "error was {:?}",
            card.calibration_error
        );
    }

    #[test]
    fn a_sparse_calibration_bucket_is_dropped_rather_than_plotted() {
        // Two samples in a bucket read as a wild miss when they are really
        // an absence of data.
        let mut entries = Vec::new();
        for _ in 0..MIN_SAMPLE {
            let mut entry = prediction(0.65, 0.02);
            entry.probability_down = 0.35;
            entry.outcome = Some(entry.resolve(110.0, Utc::now()));
            entries.push(entry);
        }
        // A lone outlier in another band.
        let mut lone = prediction(0.15, -0.03);
        lone.probability_down = 0.85;
        lone.outcome = Some(lone.resolve(90.0, Utc::now()));
        entries.push(lone);

        let card = score("ensemble", &entries);
        assert!(
            card.calibration.iter().all(|bucket| bucket.lower >= 0.6),
            "{:?}",
            card.calibration
        );
    }

    #[test]
    fn one_model_is_never_scored_against_anothers_forecasts() {
        let mut entries = Vec::new();
        for _ in 0..MIN_SAMPLE {
            let mut entry = prediction(0.9, 0.05);
            entry.probability_down = 0.1;
            entry.outcome = Some(entry.resolve(110.0, Utc::now()));
            entries.push(entry);
        }
        for _ in 0..MIN_SAMPLE {
            let mut other = prediction(0.9, 0.05);
            other.model = "baseline".to_string();
            other.probability_down = 0.1;
            other.outcome = Some(other.resolve(90.0, Utc::now()));
            entries.push(other);
        }

        assert_eq!(score("ensemble", &entries).direction_accuracy, Some(1.0));
        assert_eq!(score("baseline", &entries).direction_accuracy, Some(0.0));
    }

    #[test]
    fn a_horizon_closes_after_its_own_length() {
        let made = Utc::now();
        assert_eq!(resolve_at(made, 60), made + Duration::minutes(60));
        // A zero horizon would resolve instantly against the price it was
        // made at, scoring every forecast as flat and correct.
        assert!(resolve_at(made, 0) > made);
    }
}
