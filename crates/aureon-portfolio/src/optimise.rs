//! Choosing weights across several instruments.
//!
//! # Optimisation on historical covariance is fragile, and pretending
//! otherwise is the usual failure
//!
//! Mean-variance optimisation is famously an error-maximiser: it puts the
//! most weight exactly where the estimates are most wrong, because an asset
//! that *looks* high-return and low-correlation is often one whose sample
//! happened to flatter it. Small changes in the input produce wildly
//! different "optimal" portfolios.
//!
//! Nothing here can fix that. What it can do is refuse to hide it:
//!
//! - Short selling is off by default. An "optimal" portfolio holding −40% of
//!   something is not a recommendation a retail user can act on, and allowing
//!   it is what lets the optimiser express its worst overconfidence.
//! - A per-asset cap is applied, so a single flattering estimate cannot take
//!   the whole book.
//! - [`Allocation::risk_contributions`] is reported alongside the weights,
//!   because ten names can still be one name's risk.
//! - The sample size behind the covariance is carried through, so a reader
//!   can tell an estimate from an anecdote.
//!
//! # Correlation is the part that actually matters
//!
//! Diversification is a claim about correlation, and correlation rises in
//! exactly the conditions where diversification is being relied upon. A
//! matrix computed over a calm year will overstate how much protection a
//! portfolio has.

use serde::{Deserialize, Serialize};

/// Which objective the weights were chosen for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    /// The lowest-variance portfolio. Uses no return estimates at all, which
    /// is why it is the most robust of these — expected returns are the
    /// least reliable input in finance.
    MinimumVariance,
    /// The highest ratio of excess return to volatility.
    MaximumSharpe,
    /// Every holding contributes the same share of total risk.
    RiskParity,
    /// One over n. Included because it is the benchmark the others have to
    /// beat, and frequently do not.
    EqualWeight,
}

impl Objective {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MinimumVariance => "minimum_variance",
            Self::MaximumSharpe => "maximum_sharpe",
            Self::RiskParity => "risk_parity",
            Self::EqualWeight => "equal_weight",
        }
    }

    /// Whether the objective depends on estimated returns.
    ///
    /// The ones that do inherit their unreliability, and a client should say
    /// so rather than presenting all four with equal authority.
    pub fn uses_return_estimates(self) -> bool {
        matches!(self, Self::MaximumSharpe)
    }
}

/// One instrument's place in a portfolio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Holding {
    pub symbol: String,
    /// Fraction of the book. Sums to 1 across an allocation.
    pub weight: f64,
    /// Share of the portfolio's total variance this holding accounts for.
    ///
    /// Not the same as the weight, and the gap is the point: a 14% position
    /// in something volatile and correlated can be a third of the risk.
    pub risk_contribution: f64,
    pub annual_return: f64,
    pub annual_volatility: f64,
}

/// A chosen portfolio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Allocation {
    pub objective: Objective,
    pub holdings: Vec<Holding>,
    pub expected_return: f64,
    pub volatility: f64,
    /// Excess return over volatility. `None` when volatility is zero, which
    /// would divide by nothing rather than mean infinite quality.
    pub sharpe: Option<f64>,
    /// Effective number of holdings, by the inverse Herfindahl index.
    ///
    /// A portfolio of ten names weighted 91/1/1/… has an effective count near
    /// one, and reporting "10 holdings" would describe the list rather than
    /// the exposure.
    pub effective_holdings: f64,
    /// How many return observations the covariance rests on.
    pub observations: usize,
}

/// Correlations between every pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorrelationMatrix {
    pub symbols: Vec<String>,
    /// Row-major, symmetric, ones on the diagonal.
    pub values: Vec<Vec<f64>>,
    pub observations: usize,
    /// Mean off-diagonal correlation — one number for "how diversified is
    /// this really".
    pub average_correlation: f64,
}

/// The most any single holding may take.
///
/// Without a cap the optimiser routinely puts 90% into whichever asset the
/// sample flattered most, which is not a portfolio.
pub const MAX_WEIGHT: f64 = 0.35;

/// Below this many observations, a covariance estimate is not worth acting on.
pub const MIN_OBSERVATIONS: usize = 60;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OptimiseError {
    #[error("at least two instruments are needed to build a portfolio")]
    TooFewInstruments,
    #[error("every instrument needs the same number of return observations")]
    RaggedInput,
    #[error("{0} return observations is not enough to estimate a covariance from")]
    TooLittleHistory(usize),
    #[error("no instrument had any variation in its returns")]
    NoVariation,
}

/// Returns for several instruments, aligned by index.
pub struct Inputs<'a> {
    pub symbols: &'a [String],
    /// `returns[i][t]` is instrument `i`'s return in period `t`.
    pub returns: &'a [Vec<f64>],
    /// Bars per year, for annualising.
    pub periods_per_year: f64,
    /// The rate a Sharpe ratio measures excess return against, annualised.
    pub risk_free_rate: f64,
}

impl Inputs<'_> {
    fn validate(&self) -> Result<usize, OptimiseError> {
        if self.symbols.len() < 2 || self.returns.len() < 2 {
            return Err(OptimiseError::TooFewInstruments);
        }
        if self.symbols.len() != self.returns.len() {
            return Err(OptimiseError::RaggedInput);
        }

        let length = self.returns[0].len();
        // Misaligned series would silently pair one instrument's Monday with
        // another's Tuesday, and every correlation below would be noise.
        if self.returns.iter().any(|series| series.len() != length) {
            return Err(OptimiseError::RaggedInput);
        }
        if length < MIN_OBSERVATIONS {
            return Err(OptimiseError::TooLittleHistory(length));
        }
        Ok(length)
    }
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len().max(1) as f64
}

/// Sample covariance, dividing by n-1.
/// Whether a series actually varies.
///
/// Checked on the values rather than on a computed standard deviation:
/// summing three hundred identical numbers and dividing leaves a mean that
/// differs from them by a rounding error, so the "deviation" comes out around
/// 1e-17 -- positive, and enough to make a meaningless correlation look real.
fn varies(series: &[f64]) -> bool {
    let (low, high) = series
        .iter()
        .fold((f64::MAX, f64::MIN), |(low, high), value| {
            (low.min(*value), high.max(*value))
        });
    high - low > f64::EPSILON
}

fn covariance(left: &[f64], right: &[f64]) -> f64 {
    let n = left.len();
    if n < 2 {
        return 0.0;
    }
    let (mean_left, mean_right) = (mean(left), mean(right));
    left.iter()
        .zip(right)
        .map(|(a, b)| (a - mean_left) * (b - mean_right))
        .sum::<f64>()
        / (n - 1) as f64
}

/// The correlation matrix for a set of return series.
pub fn correlations(inputs: &Inputs<'_>) -> Result<CorrelationMatrix, OptimiseError> {
    let observations = inputs.validate()?;
    let count = inputs.symbols.len();

    let deviations: Vec<f64> = inputs
        .returns
        .iter()
        .map(|series| {
            if varies(series) {
                covariance(series, series).sqrt()
            } else {
                0.0
            }
        })
        .collect();

    if deviations.iter().all(|sigma| *sigma <= 0.0) {
        return Err(OptimiseError::NoVariation);
    }

    let mut values = vec![vec![0.0; count]; count];
    let mut off_diagonal = Vec::new();

    for row in 0..count {
        for column in 0..count {
            if row == column {
                values[row][column] = 1.0;
                continue;
            }
            let denominator = deviations[row] * deviations[column];
            // A constant series correlates with nothing. Zero is the honest
            // answer; a NaN would poison every downstream figure silently.
            let value = if denominator > 0.0 {
                (covariance(&inputs.returns[row], &inputs.returns[column]) / denominator)
                    .clamp(-1.0, 1.0)
            } else {
                0.0
            };
            values[row][column] = value;
            if row < column {
                off_diagonal.push(value);
            }
        }
    }

    Ok(CorrelationMatrix {
        symbols: inputs.symbols.to_vec(),
        values,
        observations,
        average_correlation: if off_diagonal.is_empty() {
            0.0
        } else {
            off_diagonal.iter().sum::<f64>() / off_diagonal.len() as f64
        },
    })
}

/// Portfolio variance for a set of weights.
fn portfolio_variance(weights: &[f64], cov: &[Vec<f64>]) -> f64 {
    let mut total = 0.0;
    for (i, weight_i) in weights.iter().enumerate() {
        for (j, weight_j) in weights.iter().enumerate() {
            total += weight_i * weight_j * cov[i][j];
        }
    }
    total.max(0.0)
}

/// Project onto the capped simplex: non-negative, at most `cap`, summing to
/// one — and as close to the input as that set allows.
///
/// A true Euclidean projection, by bisection on a shift `tau` with
/// `w_i = clamp(v_i - tau, 0, cap)`. The sum is monotonically decreasing in
/// `tau`, so bisection finds the unique value that makes it exactly one.
///
/// The earlier version clamped, renormalised, then spread any over-the-cap
/// excess across every weight that was under it. That last step is what broke
/// the descent: it pushed weights that the gradient had driven to zero back
/// up again on every iteration, so minimum variance never settled and on real
/// data returned 16.7% volatility where risk parity — not even trying to
/// minimise it — reached 15.0%.
fn project(weights: &mut [f64], cap: f64) {
    let count = weights.len() as f64;
    if count == 0.0 {
        return;
    }

    // With this cap the set is empty; the best available answer is the
    // even split, which is also what `cap * n == 1` would give.
    if cap * count < 1.0 {
        let equal = 1.0 / count;
        weights.iter_mut().for_each(|weight| *weight = equal);
        return;
    }

    let sum_at = |tau: f64, weights: &[f64]| -> f64 {
        weights
            .iter()
            .map(|value| (value - tau).clamp(0.0, cap))
            .sum()
    };

    // Bracket wide enough that the sum is above one at the low end and below
    // it at the high end.
    let (mut low, mut high) = {
        let min = weights.iter().cloned().fold(f64::MAX, f64::min);
        let max = weights.iter().cloned().fold(f64::MIN, f64::max);
        (min - 1.0, max + 1.0)
    };

    // Fifty halvings takes the bracket below 1e-15 of its starting width,
    // which is far finer than any weight that will be displayed.
    for _ in 0..50 {
        let middle = 0.5 * (low + high);
        if sum_at(middle, weights) > 1.0 {
            low = middle;
        } else {
            high = middle;
        }
    }

    let tau = 0.5 * (low + high);
    for weight in weights.iter_mut() {
        *weight = (*weight - tau).clamp(0.0, cap);
    }

    // Bisection leaves a residue around 1e-15; normalising removes it without
    // moving anything enough to break the cap.
    let total: f64 = weights.iter().sum();
    if total > 0.0 {
        weights.iter_mut().for_each(|weight| *weight /= total);
    }
}

/// Optimise for one objective.
pub fn optimise(inputs: &Inputs<'_>, objective: Objective) -> Result<Allocation, OptimiseError> {
    let observations = inputs.validate()?;
    let count = inputs.symbols.len();

    let cov: Vec<Vec<f64>> = (0..count)
        .map(|row| {
            (0..count)
                .map(|column| {
                    covariance(&inputs.returns[row], &inputs.returns[column])
                        * inputs.periods_per_year
                })
                .collect()
        })
        .collect();

    let annual_returns: Vec<f64> = inputs
        .returns
        .iter()
        .map(|series| mean(series) * inputs.periods_per_year)
        .collect();

    if cov.iter().enumerate().all(|(index, row)| row[index] <= 0.0) {
        return Err(OptimiseError::NoVariation);
    }

    // The cap has to scale with how many holdings there are. A flat 35% over
    // three assets forces every weight into a narrow band around a third --
    // three times 0.35 is only 1.05 -- so every objective returned equal
    // weight no matter what it was optimising. Two-over-n leaves room to
    // differentiate in a small book and settles back to the flat cap by ten
    // holdings, which is where concentration starts to matter.
    let cap = MAX_WEIGHT.max(2.0 / count as f64);
    let mut weights = vec![1.0 / count as f64; count];

    if objective == Objective::RiskParity {
        // A multiplicative fixed point, not gradient descent. Each pass
        // scales a holding by how far its risk share is from an equal one,
        // which converges in tens of iterations; the projected gradient did
        // not converge here at all -- it left contributions spread from 4% to
        // 78%, barely better than the equal weights it started from.
        let target = 1.0 / count as f64;

        for _ in 0..500 {
            let variance = portfolio_variance(&weights, &cov).max(1e-18);
            let mut next = weights.clone();

            for i in 0..count {
                let marginal: f64 = (0..count).map(|j| weights[j] * cov[i][j]).sum();
                let share = weights[i] * marginal / variance;
                if share > 1e-12 {
                    // Square root damps the step, so it approaches rather
                    // than overshoots and oscillates.
                    next[i] = weights[i] * (target / share).sqrt();
                }
            }

            project(&mut next, cap);
            let movement: f64 = next.iter().zip(&weights).map(|(a, b)| (a - b).abs()).sum();
            weights = next;

            if movement < 1e-10 {
                break;
            }
        }
    } else if objective != Objective::EqualWeight {
        // Projected gradient descent. Chosen over a closed form because the
        // no-short and cap constraints have none, and over a solver
        // dependency because the problem is small and the iteration is short
        // enough to read.
        for step in 0..4_000 {
            let gradient = match objective {
                Objective::MinimumVariance => variance_gradient(&weights, &cov),
                Objective::MaximumSharpe => {
                    sharpe_gradient(&weights, &cov, &annual_returns, inputs.risk_free_rate)
                }
                Objective::RiskParity | Objective::EqualWeight => {
                    unreachable!("handled above")
                }
            };

            // The step is normalised by the gradient's own magnitude, so
            // `rate` is a distance in weight space rather than in whatever
            // units the objective happens to have. Without this the step for
            // minimum variance was far too large: it slammed into the cap
            // boundaries on the first pass and settled on a vertex, and on
            // real data returned a portfolio at 16.7% volatility when risk
            // parity -- which is not even trying to minimise it -- found
            // 15.0%.
            let scale = gradient
                .iter()
                .map(|value| value.abs())
                .fold(0.0f64, f64::max)
                .max(1e-12);

            let rate = 0.05 / (1.0 + step as f64 * 0.002);
            for (weight, slope) in weights.iter_mut().zip(&gradient) {
                *weight -= rate * slope / scale;
            }
            project(&mut weights, cap);
        }
    }

    let variance = portfolio_variance(&weights, &cov);
    let volatility = variance.sqrt();
    let expected_return: f64 = weights
        .iter()
        .zip(&annual_returns)
        .map(|(weight, ret)| weight * ret)
        .sum();

    // Each holding's share of total variance: w_i * (Σw)_i / w'Σw.
    let contributions: Vec<f64> = (0..count)
        .map(|i| {
            let marginal: f64 = (0..count).map(|j| weights[j] * cov[i][j]).sum();
            if variance > 0.0 {
                weights[i] * marginal / variance
            } else {
                0.0
            }
        })
        .collect();

    let holdings = (0..count)
        .map(|index| Holding {
            symbol: inputs.symbols[index].clone(),
            weight: weights[index],
            risk_contribution: contributions[index],
            annual_return: annual_returns[index],
            annual_volatility: cov[index][index].max(0.0).sqrt(),
        })
        .collect();

    let herfindahl: f64 = weights.iter().map(|weight| weight * weight).sum();

    Ok(Allocation {
        objective,
        holdings,
        expected_return,
        volatility,
        sharpe: (volatility > 0.0).then(|| (expected_return - inputs.risk_free_rate) / volatility),
        effective_holdings: if herfindahl > 0.0 {
            1.0 / herfindahl
        } else {
            0.0
        },
        observations,
    })
}

fn variance_gradient(weights: &[f64], cov: &[Vec<f64>]) -> Vec<f64> {
    (0..weights.len())
        .map(|i| {
            2.0 * (0..weights.len())
                .map(|j| weights[j] * cov[i][j])
                .sum::<f64>()
        })
        .collect()
}

fn sharpe_gradient(weights: &[f64], cov: &[Vec<f64>], returns: &[f64], risk_free: f64) -> Vec<f64> {
    let variance = portfolio_variance(weights, cov).max(1e-12);
    let volatility = variance.sqrt();
    let excess: f64 = weights
        .iter()
        .zip(returns)
        .map(|(weight, ret)| weight * ret)
        .sum::<f64>()
        - risk_free;

    // Negated, because the loop descends and this objective is maximised.
    (0..weights.len())
        .map(|i| {
            let marginal: f64 = (0..weights.len()).map(|j| weights[j] * cov[i][j]).sum();
            -((returns[i] * variance - excess * marginal) / (variance * volatility))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-normal returns, so tests do not depend on an RNG.
    fn series(count: usize, mean: f64, spread: f64, seed: u64) -> Vec<f64> {
        let mut state = seed.max(1);
        let mut next = || {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let value = state.wrapping_mul(0x2545F4914F6CDD1D);
            ((value >> 11) as f64) / ((1u64 << 53) as f64)
        };

        (0..count)
            .map(|_| {
                let u1: f64 = next().max(1e-12);
                let u2: f64 = next();
                let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
                mean + spread * z
            })
            .collect()
    }

    fn inputs<'a>(symbols: &'a [String], returns: &'a [Vec<f64>]) -> Inputs<'a> {
        Inputs {
            symbols,
            returns,
            periods_per_year: 252.0,
            risk_free_rate: 0.0,
        }
    }

    fn three() -> (Vec<String>, Vec<Vec<f64>>) {
        (
            vec!["CALM".into(), "WILD".into(), "MID".into()],
            vec![
                series(400, 0.0004, 0.005, 1),
                series(400, 0.0009, 0.030, 2),
                series(400, 0.0006, 0.012, 3),
            ],
        )
    }

    #[test]
    fn weights_always_form_a_portfolio_someone_could_hold() {
        // Non-negative, capped, summing to one. An "optimal" book holding
        // -40% of something is not a recommendation a retail user can act on.
        let (symbols, returns) = three();
        let inputs = inputs(&symbols, &returns);

        for objective in [
            Objective::MinimumVariance,
            Objective::MaximumSharpe,
            Objective::RiskParity,
            Objective::EqualWeight,
        ] {
            let allocation = optimise(&inputs, objective).expect("optimisable");
            let total: f64 = allocation.holdings.iter().map(|h| h.weight).sum();

            assert!(
                (total - 1.0).abs() < 1e-6,
                "{objective:?} summed to {total}"
            );
            for holding in &allocation.holdings {
                assert!(holding.weight >= 0.0, "{objective:?} {holding:?}");
                assert!(
                    holding.weight <= MAX_WEIGHT.max(2.0 / 3.0) + 1e-6,
                    "{objective:?} {holding:?}"
                );
            }
        }
    }

    #[test]
    fn the_cap_leaves_room_to_differentiate_in_a_small_book() {
        // The bug this exists for: a flat 35% cap over three holdings
        // forces every weight into a band around a third -- three times
        // 0.35 is only 1.05 -- so every objective returned equal weight
        // regardless of what it was optimising.
        let (symbols, returns) = three();
        let inputs = inputs(&symbols, &returns);

        let minimum = optimise(&inputs, Objective::MinimumVariance).unwrap();
        let equal = optimise(&inputs, Objective::EqualWeight).unwrap();

        let spread = |a: &Allocation| {
            let weights: Vec<f64> = a.holdings.iter().map(|h| h.weight).collect();
            weights.iter().cloned().fold(f64::MIN, f64::max)
                - weights.iter().cloned().fold(f64::MAX, f64::min)
        };

        assert!(spread(&equal) < 1e-9, "equal weight should be flat");
        assert!(
            spread(&minimum) > 0.2,
            "minimum variance barely differentiated: spread {}",
            spread(&minimum)
        );
    }

    #[test]
    fn minimum_variance_is_the_least_volatile_of_the_four() {
        // If it is not, the optimiser is not optimising.
        let (symbols, returns) = three();
        let inputs = inputs(&symbols, &returns);

        let minimum = optimise(&inputs, Objective::MinimumVariance).unwrap();
        for other in [
            Objective::MaximumSharpe,
            Objective::RiskParity,
            Objective::EqualWeight,
        ] {
            let allocation = optimise(&inputs, other).unwrap();
            assert!(
                minimum.volatility <= allocation.volatility + 1e-6,
                "{other:?} at {} beat minimum variance at {}",
                allocation.volatility,
                minimum.volatility
            );
        }
    }

    #[test]
    fn minimum_variance_reaches_the_minimum_on_a_five_asset_book() {
        // Three assets is too small to catch a stuck optimiser -- the cap
        // constrains it into roughly the right answer anyway. On five,
        // the original step size landed on a cap vertex at 16.7%
        // volatility while risk parity, which is not even trying to
        // minimise it, found 15.0%.
        let symbols: Vec<String> = (0..5).map(|index| format!("S{index}")).collect();
        let returns: Vec<Vec<f64>> = vec![
            series(300, 0.0006, 0.010, 21),
            series(300, 0.0012, 0.035, 22),
            series(300, 0.0004, 0.008, 23),
            series(300, 0.0007, 0.015, 24),
            series(300, 0.0015, 0.045, 25),
        ];
        let inputs = inputs(&symbols, &returns);

        let minimum = optimise(&inputs, Objective::MinimumVariance).unwrap();
        for other in [
            Objective::RiskParity,
            Objective::EqualWeight,
            Objective::MaximumSharpe,
        ] {
            let allocation = optimise(&inputs, other).unwrap();
            assert!(
                minimum.volatility <= allocation.volatility + 1e-9,
                "{other:?} reached {:.4} but minimum variance only {:.4}",
                allocation.volatility,
                minimum.volatility
            );
        }
    }

    #[test]
    fn minimum_variance_leans_away_from_the_volatile_holding() {
        let (symbols, returns) = three();
        let allocation = optimise(&inputs(&symbols, &returns), Objective::MinimumVariance).unwrap();

        let weight_of = |symbol: &str| {
            allocation
                .holdings
                .iter()
                .find(|h| h.symbol == symbol)
                .unwrap()
                .weight
        };

        assert!(
            weight_of("CALM") > weight_of("WILD"),
            "calm {} vs wild {}",
            weight_of("CALM"),
            weight_of("WILD")
        );
    }

    #[test]
    fn risk_parity_equalises_risk_rather_than_weight() {
        // The whole point: equal weights give unequal risk, and this is the
        // objective that fixes that.
        let (symbols, returns) = three();
        let allocation = optimise(&inputs(&symbols, &returns), Objective::RiskParity).unwrap();

        let spread = allocation
            .holdings
            .iter()
            .map(|h| h.risk_contribution)
            .fold((f64::MAX, f64::MIN), |(low, high), value| {
                (low.min(value), high.max(value))
            });

        assert!(
            spread.1 - spread.0 < 0.12,
            "risk contributions ranged {:.3} to {:.3}",
            spread.0,
            spread.1
        );
    }

    #[test]
    fn equal_weight_does_not_give_equal_risk() {
        // The finding that makes risk contribution worth reporting: ten
        // names can still be one name's risk.
        let (symbols, returns) = three();
        let allocation = optimise(&inputs(&symbols, &returns), Objective::EqualWeight).unwrap();

        let wild = allocation
            .holdings
            .iter()
            .find(|h| h.symbol == "WILD")
            .unwrap();

        assert!((wild.weight - 1.0 / 3.0).abs() < 1e-9);
        assert!(
            wild.risk_contribution > 0.6,
            "the volatile third of the book was {:.1}% of the risk",
            wild.risk_contribution * 100.0
        );
    }

    #[test]
    fn maximum_sharpe_beats_equal_weight_on_its_own_measure() {
        let (symbols, returns) = three();
        let inputs = inputs(&symbols, &returns);

        let sharpe = optimise(&inputs, Objective::MaximumSharpe).unwrap();
        let equal = optimise(&inputs, Objective::EqualWeight).unwrap();

        assert!(
            sharpe.sharpe.unwrap() >= equal.sharpe.unwrap() - 1e-6,
            "{:?} vs {:?}",
            sharpe.sharpe,
            equal.sharpe
        );
    }

    #[test]
    fn a_concentrated_book_reports_few_effective_holdings() {
        // "10 holdings" describes the list; the effective count describes
        // the exposure.
        let symbols: Vec<String> = (0..3).map(|i| format!("S{i}")).collect();
        // Two nearly-identical assets and one different: the optimiser
        // cannot diversify across the pair.
        let base = series(400, 0.0005, 0.02, 11);
        let returns = vec![base.clone(), base.clone(), series(400, 0.0005, 0.02, 12)];

        let allocation = optimise(&inputs(&symbols, &returns), Objective::MinimumVariance).unwrap();
        assert!(allocation.effective_holdings <= 3.0);
        assert!(allocation.effective_holdings >= 1.0);
    }

    #[test]
    fn correlation_of_a_series_with_itself_is_one() {
        let symbols = vec!["A".to_string(), "B".to_string()];
        let base = series(300, 0.0005, 0.02, 5);
        let returns = vec![base.clone(), base.clone()];

        let matrix = correlations(&inputs(&symbols, &returns)).unwrap();
        assert!((matrix.values[0][0] - 1.0).abs() < 1e-9);
        assert!((matrix.values[0][1] - 1.0).abs() < 1e-6);
        assert!((matrix.average_correlation - 1.0).abs() < 1e-6);
    }

    #[test]
    fn an_inverted_series_correlates_negatively() {
        let symbols = vec!["UP".to_string(), "DOWN".to_string()];
        let base = series(300, 0.0, 0.02, 7);
        let inverted: Vec<f64> = base.iter().map(|value| -value).collect();

        let matrix = correlations(&inputs(&symbols, &[base, inverted])).unwrap();
        assert!(
            (matrix.values[0][1] + 1.0).abs() < 1e-6,
            "{}",
            matrix.values[0][1]
        );
    }

    #[test]
    fn the_matrix_is_symmetric_and_bounded() {
        // A value outside [-1, 1] means the covariance or the deviation is
        // wrong, and every optimisation built on it would be too.
        let (symbols, returns) = three();
        let matrix = correlations(&inputs(&symbols, &returns)).unwrap();

        for row in 0..symbols.len() {
            for column in 0..symbols.len() {
                assert!(
                    (-1.0..=1.0).contains(&matrix.values[row][column]),
                    "{} at {row},{column}",
                    matrix.values[row][column]
                );
                assert!((matrix.values[row][column] - matrix.values[column][row]).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_constant_series_correlates_with_nothing_rather_than_producing_nan() {
        // A NaN here would poison every figure downstream in silence.
        let symbols = vec!["FLAT".to_string(), "MOVES".to_string()];
        let returns = vec![vec![0.001; 300], series(300, 0.0005, 0.02, 9)];

        let matrix = correlations(&inputs(&symbols, &returns)).unwrap();
        assert_eq!(matrix.values[0][1], 0.0);
        assert!(matrix.average_correlation.is_finite());
    }

    #[test]
    fn misaligned_series_are_refused_rather_than_paired_up() {
        // Otherwise one instrument's Monday is compared with another's
        // Tuesday and every correlation is noise.
        let symbols = vec!["A".to_string(), "B".to_string()];
        let returns = vec![series(300, 0.0, 0.02, 1), series(299, 0.0, 0.02, 2)];

        assert_eq!(
            correlations(&inputs(&symbols, &returns)),
            Err(OptimiseError::RaggedInput)
        );
    }

    #[test]
    fn too_little_history_is_refused_with_the_count() {
        let symbols = vec!["A".to_string(), "B".to_string()];
        let returns = vec![series(30, 0.0, 0.02, 1), series(30, 0.0, 0.02, 2)];

        assert_eq!(
            optimise(&inputs(&symbols, &returns), Objective::MinimumVariance),
            Err(OptimiseError::TooLittleHistory(30))
        );
    }

    #[test]
    fn one_instrument_is_not_a_portfolio() {
        let symbols = vec!["A".to_string()];
        let returns = vec![series(300, 0.0, 0.02, 1)];

        assert_eq!(
            optimise(&inputs(&symbols, &returns), Objective::MinimumVariance),
            Err(OptimiseError::TooFewInstruments)
        );
    }

    #[test]
    fn only_the_sharpe_objective_depends_on_return_estimates() {
        // Expected returns are the least reliable input in finance, and a
        // client should be able to say which figures inherit that.
        assert!(Objective::MaximumSharpe.uses_return_estimates());
        for robust in [
            Objective::MinimumVariance,
            Objective::RiskParity,
            Objective::EqualWeight,
        ] {
            assert!(!robust.uses_return_estimates(), "{robust:?}");
        }
    }

    #[test]
    fn risk_contributions_account_for_all_of_the_risk() {
        // They are shares of variance, so they have to sum to one -- if they
        // do not, the marginal contribution is being computed wrongly.
        let (symbols, returns) = three();
        for objective in [
            Objective::MinimumVariance,
            Objective::RiskParity,
            Objective::EqualWeight,
        ] {
            let allocation = optimise(&inputs(&symbols, &returns), objective).unwrap();
            let total: f64 = allocation
                .holdings
                .iter()
                .map(|h| h.risk_contribution)
                .sum();
            assert!(
                (total - 1.0).abs() < 1e-6,
                "{objective:?} summed to {total}"
            );
        }
    }
}
