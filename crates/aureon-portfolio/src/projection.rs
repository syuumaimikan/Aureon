//! What a portfolio might be worth later.
//!
//! Answers "what will my assets be worth in three years?" the only honest way:
//! with a distribution, not a number. A single projected figure implies a
//! precision that does not exist, and the gap between the 5th and 95th
//! percentile is usually the most important thing on the screen.
//!
//! Paths are simulated under a one-factor model — each holding moves with a
//! shared market factor scaled by its beta, plus its own idiosyncratic noise.
//! That matters: simulating holdings independently would let diversification
//! cancel risk that a real portfolio does not cancel, and would quietly narrow
//! every band.
//!
//! The generator is seeded and deterministic, so the same inputs always give
//! the same answer. A projection that shifted on every refresh would be
//! impossible to reason about or to test.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// Trading days in a year. Used to convert annual figures to per-step ones.
const TRADING_DAYS_PER_YEAR: f64 = 252.0;

/// One position being projected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Holding {
    pub symbol: String,
    /// Current market value in the account's currency.
    pub market_value: f64,
    /// Expected annual return as a fraction. `0.07` is 7% a year.
    pub annual_drift: f64,
    /// Annualized volatility as a fraction.
    pub annual_volatility: f64,
    /// Sensitivity to the shared market factor. 1.0 moves with the market.
    #[serde(default = "default_beta")]
    pub beta: f64,
}

fn default_beta() -> f64 {
    1.0
}

/// Money added on a schedule, such as a monthly deposit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PeriodicContribution {
    pub amount: f64,
    /// Days between contributions. 30 is roughly monthly.
    pub every_days: u32,
}

/// What to project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectionRequest {
    pub holdings: Vec<Holding>,
    /// Uninvested cash. It does not grow, and it does not fall either.
    pub cash: f64,
    pub horizon_days: u32,
    /// Simulated paths. More is smoother and slower.
    #[serde(default = "default_paths")]
    pub paths: usize,
    /// Fixes the random draw so the same request always gives the same answer.
    #[serde(default = "default_seed")]
    pub seed: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contribution: Option<PeriodicContribution>,
}

fn default_paths() -> usize {
    4_000
}

fn default_seed() -> u64 {
    0x5EED_A11E
}

/// The band of outcomes at one point in time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectionPoint {
    pub date: DateTime<Utc>,
    pub days_ahead: u32,
    pub p5: f64,
    pub p25: f64,
    pub median: f64,
    pub p75: f64,
    pub p95: f64,
}

/// The projection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectionResult {
    pub as_of: DateTime<Utc>,
    pub target_date: DateTime<Utc>,
    pub horizon_days: u32,
    pub starting_value: f64,
    /// Total deposited over the horizon, if a contribution was set.
    pub total_contributions: f64,

    pub median: f64,
    pub mean: f64,
    pub p5: f64,
    pub p25: f64,
    pub p75: f64,
    pub p95: f64,

    /// Share of paths that ended below the starting value plus contributions.
    pub probability_of_loss: f64,
    /// Annualized return implied by the median path.
    pub median_annualized_return: f64,
    /// Band for charting.
    pub timeline: Vec<ProjectionPoint>,
    pub paths_simulated: usize,
}

impl ProjectionResult {
    /// Share of paths that finished at or above `target`.
    ///
    /// Recomputed from the stored percentiles is not good enough, so the
    /// simulator keeps the terminal values; see [`Projector::project_with_outcomes`].
    pub fn probability_of_reaching(&self, target: f64, terminal_values: &[f64]) -> f64 {
        if terminal_values.is_empty() {
            return 0.0;
        }
        let hits = terminal_values
            .iter()
            .filter(|value| **value >= target)
            .count();
        hits as f64 / terminal_values.len() as f64
    }
}

/// A small deterministic generator.
///
/// xorshift64* plus Box-Muller. Seeded rather than drawn from the OS because a
/// projection that changed on every refresh could neither be reasoned about
/// nor tested.
struct Rng {
    state: u64,
    /// Box-Muller produces normals in pairs; the spare is kept.
    spare: Option<f64>,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self {
            // A zero state would stay zero forever.
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
            spare: None,
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut state = self.state;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.state = state;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in (0, 1). Never exactly zero, because `ln(0)` is not finite.
    fn next_uniform(&mut self) -> f64 {
        let value = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        value.max(f64::MIN_POSITIVE)
    }

    fn next_normal(&mut self) -> f64 {
        if let Some(spare) = self.spare.take() {
            return spare;
        }
        let u1 = self.next_uniform();
        let u2 = self.next_uniform();
        let magnitude = (-2.0 * u1.ln()).sqrt();
        let angle = std::f64::consts::TAU * u2;
        self.spare = Some(magnitude * angle.sin());
        magnitude * angle.cos()
    }
}

pub struct Projector;

impl Projector {
    /// Project the portfolio forward.
    pub fn project(request: &ProjectionRequest) -> ProjectionResult {
        Self::project_with_outcomes(request).0
    }

    /// Project, and also return every path's terminal value.
    ///
    /// The caller needs the raw terminal values to answer "what is the chance
    /// I reach X?" for an arbitrary X without re-running the simulation.
    pub fn project_with_outcomes(request: &ProjectionRequest) -> (ProjectionResult, Vec<f64>) {
        let as_of = Utc::now();
        let horizon_days = request.horizon_days.max(1);
        let paths = request.paths.clamp(200, 50_000);
        let invested: f64 = request.holdings.iter().map(|h| h.market_value).sum();
        let starting_value = invested + request.cash;

        // Sample the band at ~40 points regardless of horizon, so a 10-year
        // projection is no heavier to chart than a 3-month one.
        let sample_every = (horizon_days as usize / 40).max(1);

        let mut terminal_values = Vec::with_capacity(paths);
        // samples[step_index][path_index]
        let mut samples: Vec<Vec<f64>> = Vec::new();
        let mut sample_days: Vec<u32> = Vec::new();

        for path_index in 0..paths {
            // Each path gets its own stream, so adding paths does not change
            // the ones already drawn.
            let mut rng = Rng::new(request.seed ^ ((path_index as u64).wrapping_mul(0x9E37_79B9)));

            let mut values: Vec<f64> = request.holdings.iter().map(|h| h.market_value).collect();
            let mut cash = request.cash;
            let mut contributed = 0.0;

            let mut step_sample = 0usize;
            for day in 1..=horizon_days {
                // One shared market shock per day, then per-holding noise.
                let market_shock = rng.next_normal();

                for (index, holding) in request.holdings.iter().enumerate() {
                    let daily_drift = holding.annual_drift / TRADING_DAYS_PER_YEAR;
                    let daily_vol = holding.annual_volatility / TRADING_DAYS_PER_YEAR.sqrt();

                    // Split volatility between the shared factor and the
                    // holding's own noise. With beta 1 and no idiosyncratic
                    // share, everything moves together — which is what makes a
                    // concentrated portfolio look as risky as it is.
                    let systematic = holding.beta.clamp(-3.0, 3.0);
                    let idiosyncratic = (1.0 - systematic.abs().min(1.0)).max(0.0);
                    let shock = systematic * market_shock + idiosyncratic * rng.next_normal();

                    // Lognormal step: value can approach zero but never go
                    // negative, which a simple arithmetic step would allow.
                    let log_step = (daily_drift - 0.5 * daily_vol * daily_vol) + daily_vol * shock;
                    values[index] *= log_step.exp();
                }

                if let Some(contribution) = request.contribution {
                    let every = contribution.every_days.max(1);
                    if day % every == 0 {
                        cash += contribution.amount;
                        contributed += contribution.amount;
                    }
                }

                let is_sample = day % sample_every as u32 == 0 || day == horizon_days;
                if is_sample {
                    let total: f64 = values.iter().sum::<f64>() + cash;
                    if path_index == 0 {
                        samples.push(Vec::with_capacity(paths));
                        sample_days.push(day);
                    }
                    if let Some(bucket) = samples.get_mut(step_sample) {
                        bucket.push(total);
                    }
                    step_sample += 1;
                }
            }

            let _ = contributed;
            terminal_values.push(values.iter().sum::<f64>() + cash);
        }

        let mut sorted_terminal = terminal_values.clone();
        sorted_terminal.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        let total_contributions = request
            .contribution
            .map(|contribution| {
                let every = contribution.every_days.max(1);
                (horizon_days / every) as f64 * contribution.amount
            })
            .unwrap_or(0.0);

        let timeline = samples
            .iter()
            .zip(sample_days.iter())
            .map(|(bucket, day)| {
                let mut sorted = bucket.clone();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                ProjectionPoint {
                    date: as_of + Duration::days(i64::from(*day)),
                    days_ahead: *day,
                    p5: percentile(&sorted, 0.05),
                    p25: percentile(&sorted, 0.25),
                    median: percentile(&sorted, 0.5),
                    p75: percentile(&sorted, 0.75),
                    p95: percentile(&sorted, 0.95),
                }
            })
            .collect();

        let median = percentile(&sorted_terminal, 0.5);
        let mean = terminal_values.iter().sum::<f64>() / terminal_values.len() as f64;

        // "Loss" means ending below what was put in, contributions included —
        // otherwise a portfolio that swallowed every deposit would look fine.
        let breakeven = starting_value + total_contributions;
        let probability_of_loss = terminal_values
            .iter()
            .filter(|value| **value < breakeven)
            .count() as f64
            / terminal_values.len() as f64;

        let years = f64::from(horizon_days) / 365.25;
        let median_annualized_return = if starting_value > 0.0 && years > 0.0 {
            (median / starting_value).powf(1.0 / years) - 1.0
        } else {
            0.0
        };

        (
            ProjectionResult {
                as_of,
                target_date: as_of + Duration::days(i64::from(horizon_days)),
                horizon_days,
                starting_value,
                total_contributions,
                median,
                mean,
                p5: percentile(&sorted_terminal, 0.05),
                p25: percentile(&sorted_terminal, 0.25),
                p75: percentile(&sorted_terminal, 0.75),
                p95: percentile(&sorted_terminal, 0.95),
                probability_of_loss,
                median_annualized_return,
                timeline,
                paths_simulated: paths,
            },
            terminal_values,
        )
    }
}

/// Linear-interpolated percentile of an already-sorted slice.
fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }

    let rank = fraction.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    if lower == upper {
        return sorted[lower];
    }
    let weight = rank - lower as f64;
    sorted[lower] * (1.0 - weight) + sorted[upper] * weight
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(value: f64, drift: f64, volatility: f64) -> Holding {
        Holding {
            symbol: "TEST".to_string(),
            market_value: value,
            annual_drift: drift,
            annual_volatility: volatility,
            beta: 1.0,
        }
    }

    fn request(holdings: Vec<Holding>, cash: f64, days: u32) -> ProjectionRequest {
        ProjectionRequest {
            holdings,
            cash,
            horizon_days: days,
            paths: 3_000,
            seed: 42,
            contribution: None,
        }
    }

    #[test]
    fn the_same_request_always_gives_the_same_answer() {
        let input = request(vec![holding(10_000.0, 0.07, 0.2)], 0.0, 365);
        let first = Projector::project(&input);
        let second = Projector::project(&input);

        assert_eq!(first.median, second.median);
        assert_eq!(first.p5, second.p5);
        assert_eq!(first.p95, second.p95);
    }

    #[test]
    fn a_different_seed_gives_a_different_draw() {
        let mut input = request(vec![holding(10_000.0, 0.07, 0.2)], 0.0, 365);
        let first = Projector::project(&input);
        input.seed = 43;
        let second = Projector::project(&input);

        assert_ne!(first.median, second.median);
    }

    #[test]
    fn the_median_tracks_the_expected_drift() {
        // A year at 8% drift should put the median near 8% up. Lognormal
        // medians land on exp(mu - sigma^2/2) * t compounding, so allow room.
        let input = request(vec![holding(10_000.0, 0.08, 0.15)], 0.0, 365);
        let result = Projector::project(&input);

        assert!(
            result.median > 10_300.0 && result.median < 11_400.0,
            "median was {}",
            result.median
        );
    }

    #[test]
    fn more_volatility_widens_the_band() {
        let calm = Projector::project(&request(vec![holding(10_000.0, 0.05, 0.10)], 0.0, 365));
        let wild = Projector::project(&request(vec![holding(10_000.0, 0.05, 0.40)], 0.0, 365));

        let calm_width = calm.p95 - calm.p5;
        let wild_width = wild.p95 - wild.p5;
        assert!(
            wild_width > calm_width * 2.0,
            "calm {calm_width} vs wild {wild_width}"
        );
    }

    #[test]
    fn a_longer_horizon_widens_the_band() {
        let short = Projector::project(&request(vec![holding(10_000.0, 0.07, 0.2)], 0.0, 90));
        let long = Projector::project(&request(vec![holding(10_000.0, 0.07, 0.2)], 0.0, 365 * 3));

        assert!((long.p95 - long.p5) > (short.p95 - short.p5));
    }

    #[test]
    fn cash_does_not_move() {
        // All cash: the projection is flat, whatever the horizon.
        let result = Projector::project(&request(vec![], 25_000.0, 365 * 5));
        assert!((result.median - 25_000.0).abs() < 1e-6);
        assert!((result.p5 - 25_000.0).abs() < 1e-6);
        assert!((result.p95 - 25_000.0).abs() < 1e-6);
        assert_eq!(result.probability_of_loss, 0.0);
    }

    #[test]
    fn a_value_can_approach_zero_but_never_go_negative() {
        // Ruinous volatility for five years: still nothing below zero, which an
        // arithmetic step would produce.
        let input = ProjectionRequest {
            paths: 2_000,
            ..request(vec![holding(10_000.0, -0.3, 1.5)], 0.0, 365 * 5)
        };
        let (_, terminals) = Projector::project_with_outcomes(&input);

        assert!(
            terminals.iter().all(|value| *value >= 0.0),
            "a path went negative"
        );
    }

    #[test]
    fn correlated_holdings_are_riskier_than_independent_ones() {
        // This is the point of the shared factor. Four holdings that all move
        // with the market are not diversified, and the band must show that.
        let correlated: Vec<Holding> = (0..4)
            .map(|_| Holding {
                beta: 1.0,
                ..holding(2_500.0, 0.07, 0.25)
            })
            .collect();
        let independent: Vec<Holding> = (0..4)
            .map(|_| Holding {
                beta: 0.0,
                ..holding(2_500.0, 0.07, 0.25)
            })
            .collect();

        let correlated_result = Projector::project(&request(correlated, 0.0, 365));
        let independent_result = Projector::project(&request(independent, 0.0, 365));

        assert!(
            (correlated_result.p95 - correlated_result.p5)
                > (independent_result.p95 - independent_result.p5),
            "correlated holdings should produce the wider band"
        );
    }

    #[test]
    fn contributions_are_added_and_counted() {
        let input = ProjectionRequest {
            contribution: Some(PeriodicContribution {
                amount: 500.0,
                every_days: 30,
            }),
            ..request(vec![], 1_000.0, 360)
        };
        let result = Projector::project(&input);

        // 12 deposits of 500 on top of 1,000 of cash.
        assert!((result.total_contributions - 6_000.0).abs() < 1e-6);
        assert!((result.median - 7_000.0).abs() < 1e-6);
    }

    #[test]
    fn loss_is_measured_against_contributions_too() {
        // A portfolio that ends above its starting value but below what was
        // paid in has lost money, and must be reported as such.
        let input = ProjectionRequest {
            contribution: Some(PeriodicContribution {
                amount: 1_000.0,
                every_days: 30,
            }),
            ..request(vec![holding(10_000.0, -0.5, 0.1)], 0.0, 360)
        };
        let result = Projector::project(&input);

        assert!(
            result.probability_of_loss > 0.9,
            "probability_of_loss was {}",
            result.probability_of_loss
        );
    }

    #[test]
    fn the_timeline_is_ordered_and_bounded() {
        let result = Projector::project(&request(vec![holding(10_000.0, 0.07, 0.2)], 0.0, 365 * 2));

        assert!(!result.timeline.is_empty());
        assert!(result.timeline.len() <= 45, "{}", result.timeline.len());

        for point in &result.timeline {
            assert!(point.p5 <= point.p25, "{point:?}");
            assert!(point.p25 <= point.median, "{point:?}");
            assert!(point.median <= point.p75, "{point:?}");
            assert!(point.p75 <= point.p95, "{point:?}");
        }

        for pair in result.timeline.windows(2) {
            assert!(pair[0].days_ahead < pair[1].days_ahead);
        }

        // The band should widen with time, not narrow.
        let first = &result.timeline[0];
        let last = result.timeline.last().unwrap();
        assert!((last.p95 - last.p5) > (first.p95 - first.p5));
    }

    #[test]
    fn the_last_timeline_point_is_the_horizon() {
        let result = Projector::project(&request(vec![holding(10_000.0, 0.05, 0.2)], 0.0, 100));
        assert_eq!(result.timeline.last().unwrap().days_ahead, 100);
    }

    #[test]
    fn probability_of_reaching_a_target_is_monotonic() {
        let (result, terminals) = Projector::project_with_outcomes(&request(
            vec![holding(10_000.0, 0.07, 0.2)],
            0.0,
            365,
        ));

        let low = result.probability_of_reaching(8_000.0, &terminals);
        let mid = result.probability_of_reaching(11_000.0, &terminals);
        let high = result.probability_of_reaching(20_000.0, &terminals);

        assert!(low > mid && mid > high, "{low} {mid} {high}");
        assert!((0.0..=1.0).contains(&low));
        assert!(high < 0.15, "reaching double in a year should be unlikely");
    }

    #[test]
    fn percentiles_are_ordered_at_the_horizon() {
        let result = Projector::project(&request(vec![holding(10_000.0, 0.07, 0.25)], 0.0, 365));
        assert!(result.p5 <= result.p25);
        assert!(result.p25 <= result.median);
        assert!(result.median <= result.p75);
        assert!(result.p75 <= result.p95);
    }

    #[test]
    fn an_empty_portfolio_projects_to_zero_without_panicking() {
        let result = Projector::project(&request(vec![], 0.0, 365));
        assert_eq!(result.starting_value, 0.0);
        assert_eq!(result.median, 0.0);
    }
}
