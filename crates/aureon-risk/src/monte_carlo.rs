//! Simulating where a price could end up.
//!
//! # This is not a forecast, and must not be shown as one
//!
//! A Monte Carlo run answers a narrower question than the AI does: *given
//! that returns keep behaving the way they have been*, what is the spread of
//! outcomes? It has no view. It does not read the news, does not know what
//! the company announced this morning, and will happily project a calm
//! future for a stock that is about to report.
//!
//! That is why it is reported separately from the model's forecast rather
//! than blended into it. Two numbers that disagree are informative; one
//! number that quietly averages a simulation with a prediction is neither.
//!
//! # Determinism
//!
//! The generator is seeded and explicit. A risk figure that changes every
//! time you look at it cannot be checked, quoted in a report, or reproduced
//! in a bug — and "it moved because it is random" is indistinguishable from
//! "it moved because something broke".

use serde::{Deserialize, Serialize};

/// One percentile of the simulated ending prices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Percentile {
    /// 0.05 for the 5th percentile.
    pub level: f64,
    pub price: f64,
    /// The same point as a return against the starting price.
    pub return_fraction: f64,
}

/// What a simulation found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Simulation {
    pub paths: usize,
    pub horizon_steps: usize,
    pub start_price: f64,
    /// The middle outcome. Deliberately the median rather than the mean: a
    /// lognormal's mean is dragged upward by the tail and is not the outcome
    /// anyone should picture.
    pub median_price: f64,
    pub percentiles: Vec<Percentile>,
    /// Share of paths ending above the starting price.
    pub profit_probability: f64,
    pub loss_probability: f64,
    /// The per-step drift and volatility the simulation was given, echoed so
    /// a reader can see what it assumed rather than guessing.
    pub drift_per_step: f64,
    pub volatility_per_step: f64,
    /// Worst mean drawdown across paths, as a positive fraction.
    pub expected_max_drawdown: f64,
    /// VaR and CVaR over the simulated horizon.
    ///
    /// Computed here, from every path, rather than by a caller reading the
    /// percentile list: that list holds seven points, so a 99% figure read
    /// from it lands on the 5th percentile and reports the 95% number twice.
    pub var_estimates: Vec<crate::var::VarEstimate>,
}

/// The percentiles worth reporting.
///
/// Symmetric around the median, so the downside is as visible as the upside.
pub const LEVELS: [f64; 7] = [0.05, 0.10, 0.25, 0.50, 0.75, 0.90, 0.95];

/// How many paths a run uses by default.
pub const DEFAULT_PATHS: usize = 10_000;

/// The most paths a caller may ask for.
///
/// Bounded because this runs inside a request. Ten thousand paths over a
/// ninety-step horizon is a million steps, which is already at the edge of
/// what belongs in a synchronous handler.
pub const MAX_PATHS: usize = 50_000;

/// A small, fast, reproducible generator.
///
/// xorshift64*, chosen because it needs no dependency, has a period far
/// beyond anything used here, and is deterministic given a seed — which is
/// the property that matters. It is not cryptographic and is not used for
/// anything that needs to be.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        // Zero is a fixed point for xorshift; anything else is fine.
        Self(if seed == 0 { 0x9E3779B97F4A7C15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    /// Uniform in (0, 1). Never exactly zero, because the log of zero is
    /// where a Box-Muller transform produces infinity.
    fn next_f64(&mut self) -> f64 {
        let value = ((self.next_u64() >> 11) as f64) / ((1u64 << 53) as f64);
        value.max(f64::MIN_POSITIVE)
    }

    /// One standard normal.
    fn next_normal(&mut self) -> f64 {
        let u1 = self.next_f64();
        let u2 = self.next_f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// Estimate per-step drift and volatility from a return series.
///
/// Returns `None` when there is not enough to estimate from — a simulation
/// built on two observations would produce a confident-looking fan with no
/// basis, which is worse than no fan.
pub fn estimate_parameters(returns: &[f64]) -> Option<(f64, f64)> {
    let clean: Vec<f64> = returns.iter().copied().filter(|r| r.is_finite()).collect();
    if clean.len() < 30 {
        return None;
    }

    // A constant series has no volatility to estimate. Checked on the values
    // themselves rather than on the computed sigma: summing two hundred
    // identical numbers and dividing leaves a mean that differs from them by
    // a rounding error, which produces a sigma around 1e-19 -- positive,
    // finite, and utterly meaningless. A simulation built on it would draw a
    // hairline fan that reads as certainty.
    let (low, high) = clean
        .iter()
        .fold((f64::MAX, f64::MIN), |(low, high), value| {
            (low.min(*value), high.max(*value))
        });
    if high - low <= f64::EPSILON {
        return None;
    }

    let mean = clean.iter().sum::<f64>() / clean.len() as f64;
    let variance = clean.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (clean.len() - 1) as f64;
    let sigma = variance.sqrt();

    (sigma.is_finite() && sigma > 0.0 && mean.is_finite()).then_some((mean, sigma))
}

/// Run a geometric Brownian motion simulation.
///
/// `seed` makes the result reproducible; callers should derive it from
/// something stable — the instrument and the day, say — so the same question
/// gives the same answer twice.
pub fn simulate(
    start_price: f64,
    drift_per_step: f64,
    volatility_per_step: f64,
    horizon_steps: usize,
    paths: usize,
    seed: u64,
) -> Option<Simulation> {
    if start_price <= 0.0 || !start_price.is_finite() {
        return None;
    }
    if !drift_per_step.is_finite() || !volatility_per_step.is_finite() {
        return None;
    }
    if volatility_per_step <= 0.0 || horizon_steps == 0 {
        // Without volatility every path is identical, and a fan chart of one
        // line claims certainty.
        return None;
    }

    let paths = paths.clamp(100, MAX_PATHS);
    let mut rng = Rng::new(seed);

    let mut endings = Vec::with_capacity(paths);
    let mut drawdowns = Vec::with_capacity(paths);

    // The Itô correction. Without `- sigma^2 / 2` the simulated median drifts
    // upward relative to the drift that was asked for, and the whole fan sits
    // too high -- a bias that looks like optimism rather than like a bug.
    let adjusted_drift = drift_per_step - 0.5 * volatility_per_step * volatility_per_step;

    for _ in 0..paths {
        let mut price = start_price;
        let mut peak = start_price;
        let mut worst = 0.0f64;

        for _ in 0..horizon_steps {
            let shock = rng.next_normal();
            price *= (adjusted_drift + volatility_per_step * shock).exp();

            peak = peak.max(price);
            if peak > 0.0 {
                worst = worst.max((peak - price) / peak);
            }
        }

        endings.push(price);
        drawdowns.push(worst);
    }

    endings.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));

    let percentile_at = |level: f64| -> f64 {
        let index = ((level * endings.len() as f64) as usize).min(endings.len() - 1);
        endings[index]
    };

    let median_price = percentile_at(0.5);
    let above = endings.iter().filter(|price| **price > start_price).count();
    let profit_probability = above as f64 / endings.len() as f64;

    // From every path, at the simulated horizon.
    let ending_returns: Vec<f64> = endings
        .iter()
        .map(|price| (price - start_price) / start_price)
        .collect();

    let var_estimates = [0.95, 0.99]
        .iter()
        .filter_map(|confidence| {
            let mut estimate = crate::var::historical(&ending_returns, *confidence)?;
            estimate.method = crate::var::VarMethod::MonteCarlo;
            estimate.horizon_steps = horizon_steps;
            Some(estimate)
        })
        .collect();

    Some(Simulation {
        paths: endings.len(),
        horizon_steps,
        start_price,
        median_price,
        percentiles: LEVELS
            .iter()
            .map(|level| {
                let price = percentile_at(*level);
                Percentile {
                    level: *level,
                    price,
                    return_fraction: (price - start_price) / start_price,
                }
            })
            .collect(),
        profit_probability,
        loss_probability: 1.0 - profit_probability,
        drift_per_step,
        volatility_per_step,
        expected_max_drawdown: drawdowns.iter().sum::<f64>() / drawdowns.len() as f64,
        var_estimates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(drift: f64, sigma: f64, steps: usize) -> Simulation {
        simulate(100.0, drift, sigma, steps, 5_000, 7).expect("a usable simulation")
    }

    #[test]
    fn the_same_question_gives_the_same_answer_twice() {
        // A risk figure that changes every time you look at it cannot be
        // checked, quoted, or reproduced in a bug report -- and "it moved
        // because it is random" is indistinguishable from "it moved because
        // something broke".
        let first = simulate(100.0, 0.0005, 0.02, 30, 2_000, 99).unwrap();
        let second = simulate(100.0, 0.0005, 0.02, 30, 2_000, 99).unwrap();
        assert_eq!(first, second);

        let different = simulate(100.0, 0.0005, 0.02, 30, 2_000, 100).unwrap();
        assert_ne!(first.median_price, different.median_price);
    }

    #[test]
    fn a_driftless_simulation_centres_on_where_it_started() {
        // The Itô correction is what makes this true. Without it the median
        // drifts upward and the whole fan sits too high -- a bias that reads
        // as optimism rather than as a bug.
        let simulation = run(0.0, 0.01, 60);
        let error = (simulation.median_price - 100.0).abs() / 100.0;

        assert!(error < 0.02, "median was {}", simulation.median_price);
        assert!(
            (simulation.profit_probability - 0.5).abs() < 0.04,
            "profit probability was {}",
            simulation.profit_probability
        );
    }

    #[test]
    fn a_positive_drift_moves_the_whole_distribution_up() {
        let flat = run(0.0, 0.01, 60);
        let rising = run(0.002, 0.01, 60);

        assert!(rising.median_price > flat.median_price);
        assert!(rising.profit_probability > flat.profit_probability);
    }

    #[test]
    fn more_volatility_widens_the_fan_without_moving_its_centre() {
        let calm = run(0.0, 0.005, 60);
        let wild = run(0.0, 0.03, 60);

        let width = |s: &Simulation| {
            let low = s.percentiles.first().unwrap().price;
            let high = s.percentiles.last().unwrap().price;
            high - low
        };

        assert!(width(&wild) > width(&calm) * 3.0);
        assert!((calm.median_price - wild.median_price).abs() / 100.0 < 0.06);
    }

    #[test]
    fn the_percentiles_are_ordered() {
        // Out of order means the sort or the indexing is wrong, and a fan
        // chart drawn from them would cross itself.
        let simulation = run(0.001, 0.02, 45);
        for pair in simulation.percentiles.windows(2) {
            assert!(
                pair[1].price >= pair[0].price,
                "{:?} then {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn the_downside_is_reported_as_prominently_as_the_upside() {
        // A panel showing the 95th percentile without the 5th is not a risk
        // tool.
        let simulation = run(0.0, 0.02, 30);
        let levels: Vec<f64> = simulation.percentiles.iter().map(|p| p.level).collect();

        assert!(levels.contains(&0.05));
        assert!(levels.contains(&0.95));
        assert!((simulation.profit_probability + simulation.loss_probability - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_assumptions_are_echoed_back() {
        // A reader has to be able to see what the simulation assumed rather
        // than guessing, because the answer is entirely a function of it.
        let simulation = run(0.0012, 0.017, 20);
        assert_eq!(simulation.drift_per_step, 0.0012);
        assert_eq!(simulation.volatility_per_step, 0.017);
        assert_eq!(simulation.horizon_steps, 20);
    }

    #[test]
    fn a_simulation_with_no_volatility_is_refused() {
        // Every path would be identical, and a fan chart of one line claims
        // certainty.
        assert!(simulate(100.0, 0.001, 0.0, 30, 1_000, 1).is_none());
        assert!(simulate(100.0, 0.001, -0.01, 30, 1_000, 1).is_none());
        assert!(simulate(100.0, 0.001, 0.02, 0, 1_000, 1).is_none());
    }

    #[test]
    fn an_unusable_price_is_refused() {
        assert!(simulate(0.0, 0.001, 0.02, 30, 1_000, 1).is_none());
        assert!(simulate(-5.0, 0.001, 0.02, 30, 1_000, 1).is_none());
        assert!(simulate(f64::NAN, 0.001, 0.02, 30, 1_000, 1).is_none());
    }

    #[test]
    fn the_path_count_is_bounded_in_both_directions() {
        // Too few is noise; too many does not belong in a request.
        assert_eq!(simulate(100.0, 0.0, 0.02, 5, 1, 1).unwrap().paths, 100);
        assert_eq!(
            simulate(100.0, 0.0, 0.02, 5, 10_000_000, 1).unwrap().paths,
            MAX_PATHS
        );
    }

    #[test]
    fn parameters_are_refused_from_too_short_a_history() {
        // A fan built on two observations looks as confident as one built on
        // two thousand, which is worse than no fan.
        assert!(estimate_parameters(&[0.01, -0.02]).is_none());
        assert!(estimate_parameters(&vec![0.001; 29]).is_none());
        // Constant returns have no volatility to estimate.
        assert!(estimate_parameters(&vec![0.001; 200]).is_none());
    }

    #[test]
    fn parameters_come_back_from_a_real_series() {
        let returns: Vec<f64> = (0..500)
            .map(|index| if index % 3 == 0 { 0.02 } else { -0.01 })
            .collect();
        let (drift, sigma) = estimate_parameters(&returns).expect("estimable");

        assert!(drift.is_finite());
        assert!(sigma > 0.0);
    }

    #[test]
    fn the_two_confidence_levels_report_different_numbers() {
        // The bug this exists for: reading VaR from the seven-point
        // percentile list meant the 99% figure fell back to the 5th
        // percentile and repeated the 95% number, with CVaR equal to VaR.
        let simulation = run(0.0, 0.02, 30);

        let at = |confidence: f64| {
            simulation
                .var_estimates
                .iter()
                .find(|e| e.confidence == confidence)
                .expect("an estimate")
        };

        let ninety_five = at(0.95);
        let ninety_nine = at(0.99);

        assert!(
            ninety_nine.var > ninety_five.var,
            "99% {} should exceed 95% {}",
            ninety_nine.var,
            ninety_five.var
        );
        assert!(
            ninety_five.cvar > ninety_five.var,
            "cvar {} should exceed var {}",
            ninety_five.cvar,
            ninety_five.var
        );
        assert_eq!(ninety_five.method, crate::var::VarMethod::MonteCarlo);
        assert_eq!(ninety_five.samples, simulation.paths);
    }

    #[test]
    fn a_simulated_figure_states_the_horizon_it_looked_over() {
        // A one-day historical VaR and a thirty-day simulated one are both
        // "VaR"; without the horizon they sit in one table and the
        // simulation looks catastrophically riskier than it is.
        let simulation = run(0.0, 0.02, 30);
        for estimate in &simulation.var_estimates {
            assert_eq!(estimate.horizon_steps, 30);
        }
    }
}
