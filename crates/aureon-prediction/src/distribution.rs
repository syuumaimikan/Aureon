//! The shape of a forecast, not just its midpoint.
//!
//! # This does not invent a distribution
//!
//! A prediction already states three things: an expected return, an interval,
//! and the confidence level that interval was drawn at. Those three pin a
//! normal distribution exactly — the interval's width divided by twice its
//! z-score *is* the standard deviation. What follows renders that, as a
//! histogram and as threshold probabilities.
//!
//! So this is a restatement of a claim the model already made, in a form
//! that answers "what are the odds of losing more than 10%" without the
//! reader doing arithmetic. It is not new information and must never be
//! presented as if it were — [`ReturnDistribution::is_parametric`] exists so
//! a client can say so.
//!
//! # Why normal, when returns are not
//!
//! Because the interval is all there is to work from. A fatter-tailed fit
//! would put numbers in the tails that no upstream model ever claimed, and
//! inventing tail risk is as dishonest as hiding it. When a model starts
//! publishing its own quantiles, this should read those instead — the type
//! records which happened.

use serde::{Deserialize, Serialize};

/// How the distribution was arrived at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistributionSource {
    /// Derived from the stated interval. Adds no information.
    IntervalNormal,
    /// The model published quantiles of its own.
    ModelQuantiles,
}

/// One column of the histogram.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReturnBucket {
    /// Inclusive lower edge, as a return fraction. `-0.10` is −10%.
    ///
    /// `None` on the first bucket, meaning unbounded below. An `f64`
    /// infinity would be the obvious encoding but JSON has no infinity and
    /// serialises it as `null` — indistinguishable from a missing field, so
    /// the absence is made explicit instead.
    pub lower: Option<f64>,
    /// Exclusive upper edge. `None` on the last bucket, unbounded above.
    pub upper: Option<f64>,
    /// Probability the return lands in this bucket.
    pub probability: f64,
}

/// "The chance of doing better than this."
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThresholdProbability {
    /// The return being asked about, as a fraction.
    pub threshold: f64,
    /// P(return > threshold) when `above`, P(return < threshold) otherwise.
    pub probability: f64,
    pub above: bool,
}

/// A forecast's full shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReturnDistribution {
    pub source: DistributionSource,
    /// The centre, as a return fraction.
    pub mean: f64,
    /// The spread implied by the interval.
    pub standard_deviation: f64,
    pub buckets: Vec<ReturnBucket>,
    pub thresholds: Vec<ThresholdProbability>,
}

impl ReturnDistribution {
    /// Whether this adds nothing beyond the interval it came from.
    ///
    /// A client showing a histogram should say so, because a chart of a
    /// distribution looks like measured data and this one is a restatement.
    pub fn is_parametric(&self) -> bool {
        self.source == DistributionSource::IntervalNormal
    }
}

/// The thresholds worth answering by default.
///
/// Symmetric, so the downside questions are as prominent as the upside ones.
/// A panel that offers "chance of +10%" without "chance of −10%" is not a
/// forecast, it is advertising.
pub const DEFAULT_THRESHOLDS: [f64; 6] = [-0.10, -0.05, -0.02, 0.02, 0.05, 0.10];

/// Bucket edges, in return fractions.
///
/// Open at both ends. A closed lowest bucket drops the mass below it, which
/// under-represents extreme loss on a chart people read to judge downside —
/// the one direction it must not err in. The outer buckets are rendered as
/// "worse than -20%" and "better than +20%".
const BUCKET_EDGES: [f64; 11] = [
    f64::NEG_INFINITY,
    -0.20,
    -0.10,
    -0.05,
    -0.02,
    0.0,
    0.02,
    0.05,
    0.10,
    0.20,
    f64::INFINITY,
];

/// The standard normal CDF.
///
/// Via `erf`, using Abramowitz & Stegun 7.1.26 — accurate to about 1.5e-7,
/// which is far finer than any probability shown to a person.
fn normal_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2))
}

fn erf(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();

    const A1: f64 = 0.254829592;
    const A2: f64 = -0.284496736;
    const A3: f64 = 1.421413741;
    const A4: f64 = -1.453152027;
    const A5: f64 = 1.061405429;
    const P: f64 = 0.3275911;

    let t = 1.0 / (1.0 + P * x);
    let y = 1.0 - (((((A5 * t + A4) * t) + A3) * t + A2) * t + A1) * t * (-x * x).exp();
    sign * y
}

/// The z-score whose two-sided interval covers `confidence`.
///
/// A small table rather than an inverse-CDF approximation: the confidence
/// levels a model actually publishes are a handful of round numbers, and a
/// table is exact for those and obviously wrong for anything else, which is
/// easier to notice than a subtly bad approximation.
fn z_for(confidence: f64) -> f64 {
    const TABLE: [(f64, f64); 7] = [
        (0.50, 0.674),
        (0.68, 0.994),
        (0.80, 1.282),
        (0.90, 1.645),
        (0.95, 1.960),
        (0.98, 2.326),
        (0.99, 2.576),
    ];

    TABLE
        .iter()
        .min_by(|left, right| {
            (left.0 - confidence)
                .abs()
                .partial_cmp(&(right.0 - confidence).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(_, z)| *z)
        .unwrap_or(1.96)
}

/// Build a distribution from what a prediction already states.
///
/// `interval_low` and `interval_high` are **return fractions**, matching
/// [`aureon_core::PredictionInterval`] — not prices. Treating them as prices
/// and dividing by the spot yields a spread a hundredth of its real size,
/// which renders as near-certainty rather than as an obvious error.
///
/// Returns `None` when there is nothing coherent to build from: an interval
/// with no width would produce a spike at the mean that reads as certainty.
pub fn from_return_interval(
    expected_return: f64,
    interval_low: f64,
    interval_high: f64,
    confidence_level: f64,
) -> Option<ReturnDistribution> {
    if !expected_return.is_finite() {
        return None;
    }

    let width = interval_high - interval_low;

    if !width.is_finite() || width <= 0.0 {
        // A zero-width interval is not certainty, it is a missing interval.
        // Rendering it as a spike would claim the model knows the answer.
        return None;
    }

    let z = z_for(confidence_level);
    let sigma = width / (2.0 * z);
    if !sigma.is_finite() || sigma <= 0.0 {
        return None;
    }

    let buckets = BUCKET_EDGES
        .windows(2)
        .map(|edges| {
            let (lower, upper) = (edges[0], edges[1]);
            ReturnBucket {
                lower: lower.is_finite().then_some(lower),
                upper: upper.is_finite().then_some(upper),
                probability: mass_between(expected_return, sigma, lower, upper),
            }
        })
        .collect();

    let thresholds = DEFAULT_THRESHOLDS
        .iter()
        .map(|threshold| {
            // Above for gains, below for losses: "the chance of making more
            // than 5%" and "the chance of losing more than 5%" are the two
            // questions a reader actually has, and each is on the side of
            // zero it belongs to.
            let above = *threshold > 0.0;
            let cdf = normal_cdf((threshold - expected_return) / sigma);
            ThresholdProbability {
                threshold: *threshold,
                probability: if above { 1.0 - cdf } else { cdf },
                above,
            }
        })
        .collect();

    Some(ReturnDistribution {
        source: DistributionSource::IntervalNormal,
        mean: expected_return,
        standard_deviation: sigma,
        buckets,
        thresholds,
    })
}

/// Probability mass between two return levels.
fn mass_between(mean: f64, sigma: f64, lower: f64, upper: f64) -> f64 {
    let low = if lower.is_infinite() && lower < 0.0 {
        0.0
    } else {
        normal_cdf((lower - mean) / sigma)
    };
    let high = if upper.is_infinite() {
        1.0
    } else {
        normal_cdf((upper - mean) / sigma)
    };
    (high - low).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A forecast centred on zero with a ±10% interval at 95%.
    fn centred() -> ReturnDistribution {
        from_return_interval(0.0, -0.10, 0.10, 0.95).expect("a usable interval")
    }

    #[test]
    fn the_spread_comes_from_the_interval_the_model_published() {
        // ±10% at 95% means 1.96 sigma each side, so sigma is about 5.1%.
        let distribution = centred();
        assert!(
            (distribution.standard_deviation - 0.10 / 1.96).abs() < 1e-6,
            "sigma was {}",
            distribution.standard_deviation
        );
        assert_eq!(distribution.mean, 0.0);
    }

    #[test]
    fn the_buckets_are_a_probability_distribution() {
        // They have to sum to one, or a histogram drawn from them is lying
        // about something. This caught a closed lowest bucket that dropped
        // the mass below -20% -- under-representing extreme loss on a chart
        // people read to judge downside.
        let total: f64 = centred()
            .buckets
            .iter()
            .map(|bucket| bucket.probability)
            .sum();
        assert!((total - 1.0).abs() < 1e-6, "summed to {total}");
    }

    #[test]
    fn the_tails_are_open_at_both_ends() {
        // A wide forecast puts real mass past +/-20%, and a closed bucket
        // would silently discard it.
        let wide = from_return_interval(0.0, -0.50, 0.50, 0.95).unwrap();
        let first = wide.buckets.first().unwrap();
        let last = wide.buckets.last().unwrap();

        assert_eq!(first.lower, None, "the left tail must be open");
        assert_eq!(last.upper, None, "the right tail must be open");
        assert!(
            first.probability > 0.01,
            "left tail was {}",
            first.probability
        );
        assert!(
            last.probability > 0.01,
            "right tail was {}",
            last.probability
        );

        let total: f64 = wide.buckets.iter().map(|b| b.probability).sum();
        assert!((total - 1.0).abs() < 1e-6, "summed to {total}");
    }

    #[test]
    fn a_symmetric_forecast_gives_symmetric_odds() {
        let distribution = centred();
        let up = distribution
            .thresholds
            .iter()
            .find(|entry| entry.threshold == 0.05)
            .unwrap();
        let down = distribution
            .thresholds
            .iter()
            .find(|entry| entry.threshold == -0.05)
            .unwrap();

        assert!(
            (up.probability - down.probability).abs() < 1e-6,
            "{} vs {}",
            up.probability,
            down.probability
        );
    }

    #[test]
    fn the_interval_covers_what_it_claims_to() {
        // A 95% interval whose implied distribution covers 80% would be a
        // sign the derivation is wrong, and it is the whole basis of this.
        let distribution = centred();
        let sigma = distribution.standard_deviation;
        let covered = normal_cdf(0.10 / sigma) - normal_cdf(-0.10 / sigma);
        assert!((covered - 0.95).abs() < 0.005, "covered {covered}");
    }

    #[test]
    fn a_bullish_forecast_makes_gains_likelier_than_losses() {
        let distribution =
            from_return_interval(0.06, -0.02, 0.14, 0.95).expect("a usable interval");

        let up = distribution
            .thresholds
            .iter()
            .find(|entry| entry.threshold == 0.05)
            .unwrap();
        let down = distribution
            .thresholds
            .iter()
            .find(|entry| entry.threshold == -0.05)
            .unwrap();

        assert!(up.probability > 0.5, "{}", up.probability);
        assert!(down.probability < 0.05, "{}", down.probability);
    }

    #[test]
    fn downside_thresholds_are_offered_alongside_upside_ones() {
        // A panel that answers "chance of +10%" without "chance of -10%" is
        // not a forecast, it is advertising.
        let thresholds: Vec<f64> = centred()
            .thresholds
            .iter()
            .map(|entry| entry.threshold)
            .collect();

        for level in [0.02, 0.05, 0.10] {
            assert!(thresholds.contains(&level), "missing +{level}");
            assert!(thresholds.contains(&-level), "missing -{level}");
        }
    }

    #[test]
    fn a_zero_width_interval_is_refused_rather_than_drawn_as_certainty() {
        // It means the interval is missing, not that the model is sure.
        assert!(from_return_interval(0.0, 0.0, 0.0, 0.95).is_none());
        assert!(from_return_interval(0.0, 0.10, -0.10, 0.95).is_none());
    }

    #[test]
    fn an_unusable_expected_return_produces_nothing() {
        assert!(from_return_interval(f64::NAN, -0.10, 0.10, 0.95).is_none());
        assert!(from_return_interval(f64::INFINITY, -0.10, 0.10, 0.95).is_none());
    }

    #[test]
    fn the_bounds_are_read_as_returns_not_as_prices() {
        // The bug this test exists for: `PredictionInterval` carries return
        // fractions, and treating them as prices divided by the spot gave a
        // spread a hundredth of its real size -- which rendered as
        // near-certainty rather than as an obvious error.
        //
        // A real forecast: +1.36% expected, -2.74% to +5.76% at 95%.
        let real = from_return_interval(0.0136, -0.0274, 0.0576, 0.95).unwrap();

        // Width 8.5% over 2 x 1.96 sigma is about 2.2%, not 0.01%.
        assert!(
            (real.standard_deviation - 0.0217).abs() < 0.001,
            "sigma was {}",
            real.standard_deviation
        );
    }

    #[test]
    fn a_wider_confidence_level_implies_a_tighter_sigma() {
        // The same interval quoted at 99% describes a *less* variable
        // outcome than one quoted at 68%, because it has to reach further to
        // cover the same span.
        let tight = from_return_interval(0.0, -0.10, 0.10, 0.99).unwrap();
        let loose = from_return_interval(0.0, -0.10, 0.10, 0.68).unwrap();
        assert!(tight.standard_deviation < loose.standard_deviation);
    }

    #[test]
    fn the_source_says_it_adds_nothing_the_interval_did_not() {
        // A histogram looks like measured data. This one is a restatement,
        // and a client has to be able to say so.
        assert!(centred().is_parametric());
        assert_eq!(centred().source, DistributionSource::IntervalNormal);
    }

    #[test]
    fn the_normal_cdf_matches_known_values() {
        // If this drifts, every probability on the panel is wrong by the
        // same invisible amount.
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-6);
        assert!((normal_cdf(1.0) - 0.8413447).abs() < 1e-5);
        assert!((normal_cdf(-1.0) - 0.1586553).abs() < 1e-5);
        assert!((normal_cdf(1.96) - 0.9750021).abs() < 1e-5);
        assert!((normal_cdf(-1.96) - 0.0249979).abs() < 1e-5);
    }

    #[test]
    fn every_probability_is_a_probability() {
        let distribution =
            from_return_interval(0.30, -0.40, 1.00, 0.90).expect("a usable interval");

        for bucket in &distribution.buckets {
            assert!((0.0..=1.0).contains(&bucket.probability), "{bucket:?}");
        }
        for entry in &distribution.thresholds {
            assert!((0.0..=1.0).contains(&entry.probability), "{entry:?}");
        }
    }
}
