//! Value at Risk, by three methods that disagree on purpose.
//!
//! # Why three
//!
//! Each makes a different assumption, and where they disagree is itself the
//! finding. Historical VaR assumes the future resembles the sample it was
//! given. Parametric VaR assumes returns are normal, which they are not —
//! it is reliably too optimistic in the tail. Monte Carlo assumes the
//! distribution it is asked to draw from.
//!
//! Reporting one number would hide that. Reporting all three lets a reader
//! see when a portfolio's risk depends on which assumption you make, which is
//! exactly when it deserves more attention rather than less.
//!
//! # VaR is not the worst case
//!
//! A 95% VaR is the loss exceeded one day in twenty. It says nothing about
//! how bad those days get — that is what CVaR is for, and why every response
//! here carries both. A risk panel showing VaR alone invites the reading that
//! it is a floor, and it is not.

use serde::{Deserialize, Serialize};

/// How a figure was arrived at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VarMethod {
    /// The empirical quantile of the returns actually observed.
    Historical,
    /// Mean and standard deviation, assuming normality.
    Parametric,
    /// Simulated paths.
    MonteCarlo,
}

impl VarMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Historical => "historical",
            Self::Parametric => "parametric",
            Self::MonteCarlo => "monte_carlo",
        }
    }
}

/// One VaR/CVaR pair at one confidence level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VarEstimate {
    pub method: VarMethod,
    /// 0.95 or 0.99.
    pub confidence: f64,
    /// The loss exceeded `1 - confidence` of the time, as a positive
    /// fraction. `0.031` means a 3.1% loss.
    ///
    /// Positive-as-loss because every reader of a risk panel reads it that
    /// way, and a signed convention invites a sign error nobody notices.
    pub var: f64,
    /// The mean loss *given* that the VaR was exceeded. Always at least as
    /// large as `var`, and usually much larger.
    pub cvar: f64,
    /// How many observations or paths this rests on. A VaR from forty daily
    /// returns is arithmetic, not a measurement, and the count is what lets
    /// a reader tell which they are looking at.
    pub samples: usize,
    /// How many bars ahead this figure looks.
    ///
    /// Carried per estimate because they differ. A one-day historical VaR and
    /// a thirty-day simulated one are both "VaR", and putting them in one
    /// table without this makes the simulation look catastrophically riskier
    /// when it is merely looking further ahead.
    pub horizon_steps: usize,
}

/// Everything the risk panel needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiskProfile {
    pub estimates: Vec<VarEstimate>,
    /// Worst peak-to-trough fall in the sample, as a positive fraction.
    pub max_drawdown: f64,
    /// Annualised standard deviation of returns.
    pub volatility: f64,
    /// Named so a client can say a figure is thin rather than showing it
    /// with the same confidence as a well-supported one.
    pub thin_sample: bool,
}

/// Below this many returns, the figures are reported but flagged.
///
/// A 99% VaR needs at least a hundred observations before the quantile it
/// names has been observed even once; below that it is an extrapolation
/// wearing a measurement's clothing.
pub const MIN_SAMPLES: usize = 100;

/// The empirical quantile of losses.
///
/// No distribution assumed: this is the loss that `1 - confidence` of the
/// observed returns were worse than. Its weakness is the mirror of its
/// strength — it cannot report a loss larger than the worst one in the
/// sample, so a calm year produces a reassuring number.
pub fn historical(returns: &[f64], confidence: f64) -> Option<VarEstimate> {
    if returns.is_empty() || !(0.5..1.0).contains(&confidence) {
        return None;
    }

    let mut sorted: Vec<f64> = returns.iter().copied().filter(|r| r.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));

    // The index of the quantile in the *loss* tail, which is the low end of
    // the sorted returns.
    //
    // `ceil` then step back one, not `floor`. With a thousand observations of
    // which exactly ten are losses, `floor(0.01 * 1000)` is 10 -- the
    // *eleventh* value, the first one past the tail -- so a 99% VaR over a
    // sample with exactly 1% losses reported zero risk. Erring toward the
    // worse observation is also the right direction for a risk figure.
    // The epsilon is not decoration. `1.0 - 0.99` is `0.010000000000000009`
    // in binary floating point, so over a thousand observations the product
    // is `10.000000000000009` and `ceil` returns 11 -- one past the tail,
    // reporting zero risk for a sample that is 1% losses. Nudging down by a
    // billionth cannot change a genuine boundary and does fix this one.
    let position = ((1.0 - confidence) * sorted.len() as f64 - 1e-9).ceil() as usize;
    let index = position.max(1).min(sorted.len()) - 1;
    let threshold = sorted[index];

    // The mean of everything at or beyond the threshold. Taking the strictly
    // worse ones would leave the tail empty whenever the threshold is the
    // minimum, which is exactly the small-sample case.
    let tail: Vec<f64> = sorted.iter().copied().take(index + 1).collect();
    let cvar_return = tail.iter().sum::<f64>() / tail.len() as f64;

    Some(VarEstimate {
        method: VarMethod::Historical,
        confidence,
        // Reported as a positive loss. A gain at the quantile -- possible in
        // a strong sample -- means no loss at that level, so it floors at 0.
        var: (-threshold).max(0.0),
        cvar: (-cvar_return).max(0.0),
        samples: sorted.len(),
        // One bar: each observation is a single-period return.
        horizon_steps: 1,
    })
}

/// Mean and standard deviation, assuming a normal distribution.
///
/// Included because it is what most tools report and a reader will expect to
/// see it — and because comparing it against the historical figure shows how
/// much the normal assumption is flattering the portfolio. Returns have
/// fatter tails than a normal, so this is reliably the most optimistic of
/// the three.
pub fn parametric(returns: &[f64], confidence: f64) -> Option<VarEstimate> {
    let clean: Vec<f64> = returns.iter().copied().filter(|r| r.is_finite()).collect();
    if clean.len() < 2 || !(0.5..1.0).contains(&confidence) {
        return None;
    }

    let mean = clean.iter().sum::<f64>() / clean.len() as f64;
    // Sample variance, dividing by n-1: with n it understates the spread,
    // and understating spread is the wrong direction for a risk figure.
    let variance = clean.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (clean.len() - 1) as f64;
    let sigma = variance.sqrt();

    if !sigma.is_finite() || sigma <= 0.0 {
        return None;
    }

    let z = z_score(confidence);
    let var = -(mean - z * sigma);

    // The closed form for a normal: E[X | X < -VaR] = mean - sigma * phi(z)/(1-c).
    let density = (-0.5 * z * z).exp() / (2.0 * std::f64::consts::PI).sqrt();
    let cvar = -(mean - sigma * density / (1.0 - confidence));

    Some(VarEstimate {
        method: VarMethod::Parametric,
        confidence,
        var: var.max(0.0),
        cvar: cvar.max(0.0),
        samples: clean.len(),
        horizon_steps: 1,
    })
}

/// The z-score for a one-sided confidence level.
fn z_score(confidence: f64) -> f64 {
    const TABLE: [(f64, f64); 6] = [
        (0.90, 1.2816),
        (0.95, 1.6449),
        (0.975, 1.9600),
        (0.99, 2.3263),
        (0.995, 2.5758),
        (0.999, 3.0902),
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
        .unwrap_or(1.6449)
}

/// The worst peak-to-trough fall in a return series, as a positive fraction.
pub fn max_drawdown(returns: &[f64]) -> f64 {
    let mut equity = 1.0f64;
    let mut peak = 1.0f64;
    let mut worst = 0.0f64;

    for value in returns.iter().copied().filter(|r| r.is_finite()) {
        equity *= 1.0 + value;
        peak = peak.max(equity);
        if peak > 0.0 {
            worst = worst.max((peak - equity) / peak);
        }
    }
    worst
}

/// Annualised standard deviation.
///
/// `periods_per_year` is what makes this comparable across timeframes: 252
/// for daily equities, 365 for crypto, 8_760 for hourly crypto. Passing the
/// wrong one scales the answer by the square root of the ratio, which is a
/// large and silent error.
pub fn volatility(returns: &[f64], periods_per_year: f64) -> f64 {
    let clean: Vec<f64> = returns.iter().copied().filter(|r| r.is_finite()).collect();
    if clean.len() < 2 {
        return 0.0;
    }

    let mean = clean.iter().sum::<f64>() / clean.len() as f64;
    let variance = clean.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (clean.len() - 1) as f64;
    variance.sqrt() * periods_per_year.max(1.0).sqrt()
}

/// Build the full profile at both standard confidence levels.
pub fn profile(returns: &[f64], periods_per_year: f64) -> RiskProfile {
    let mut estimates = Vec::new();

    for confidence in [0.95, 0.99] {
        estimates.extend(historical(returns, confidence));
        estimates.extend(parametric(returns, confidence));
    }

    RiskProfile {
        max_drawdown: max_drawdown(returns),
        volatility: volatility(returns, periods_per_year),
        thin_sample: returns.len() < MIN_SAMPLES,
        estimates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic normal-ish sample, so tests do not depend on an RNG.
    fn sample(count: usize, mean: f64, spread: f64) -> Vec<f64> {
        // Box-Muller on a simple LCG: reproducible, and good enough for the
        // distributional properties these tests check.
        let mut state = 42u64;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 11) as f64) / ((1u64 << 53) as f64)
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

    #[test]
    fn a_loss_is_reported_as_a_positive_number() {
        // Every reader of a risk panel reads it that way, and a signed
        // convention invites a sign error nobody notices.
        let returns = sample(1_000, 0.0, 0.02);
        let estimate = historical(&returns, 0.95).unwrap();

        assert!(estimate.var > 0.0, "{}", estimate.var);
        assert!(estimate.cvar > 0.0, "{}", estimate.cvar);
    }

    #[test]
    fn cvar_is_never_smaller_than_var() {
        // It is the mean of the losses beyond the threshold, so it cannot
        // be. If it ever were, the tail is being computed on the wrong side.
        for confidence in [0.95, 0.99] {
            for returns in [sample(500, 0.0, 0.02), sample(500, 0.001, 0.05)] {
                let historical = historical(&returns, confidence).unwrap();
                assert!(
                    historical.cvar >= historical.var - 1e-12,
                    "historical {} < {}",
                    historical.cvar,
                    historical.var
                );

                let parametric = parametric(&returns, confidence).unwrap();
                assert!(
                    parametric.cvar >= parametric.var - 1e-12,
                    "parametric {} < {}",
                    parametric.cvar,
                    parametric.var
                );
            }
        }
    }

    #[test]
    fn a_higher_confidence_level_reports_a_larger_loss() {
        let returns = sample(2_000, 0.0, 0.02);

        let ninety_five = historical(&returns, 0.95).unwrap();
        let ninety_nine = historical(&returns, 0.99).unwrap();
        assert!(ninety_nine.var > ninety_five.var);
    }

    #[test]
    fn the_parametric_figure_matches_the_closed_form_on_normal_data() {
        // If this drifts, the number most tools report is wrong here and
        // nothing else would catch it.
        let returns = sample(20_000, 0.0, 0.01);
        let estimate = parametric(&returns, 0.95).unwrap();

        // 1.6449 sigma for a zero-mean normal.
        assert!(
            (estimate.var - 0.01 * 1.6449).abs() < 0.0008,
            "var was {}",
            estimate.var
        );
    }

    #[test]
    fn the_normal_assumption_flatters_a_fat_tailed_sample() {
        // The reason all three methods are reported. A few large losses in
        // an otherwise calm series barely move the standard deviation, so
        // the parametric figure stays low while the empirical one does not.
        let mut returns = vec![0.001f64; 1_000];
        for index in 0..10 {
            returns[index * 100] = -0.25;
        }

        let empirical = historical(&returns, 0.99).unwrap();
        let normal = parametric(&returns, 0.99).unwrap();

        assert!(
            empirical.var > normal.var,
            "empirical {} should exceed normal {}",
            empirical.var,
            normal.var
        );
    }

    #[test]
    fn a_sample_with_no_losses_reports_no_loss_rather_than_a_negative_one() {
        // A gain at the quantile means nothing was lost at that level. A
        // negative VaR would render as a guaranteed profit.
        let returns = vec![0.01f64; 200];
        let estimate = historical(&returns, 0.95).unwrap();

        assert_eq!(estimate.var, 0.0);
        assert_eq!(estimate.cvar, 0.0);
    }

    #[test]
    fn a_thin_sample_is_flagged_rather_than_hidden() {
        // A 99% VaR over forty observations is an extrapolation wearing a
        // measurement's clothing.
        let thin = profile(&sample(40, 0.0, 0.02), 252.0);
        assert!(thin.thin_sample);
        assert!(!thin.estimates.is_empty(), "figures are still reported");

        let thick = profile(&sample(500, 0.0, 0.02), 252.0);
        assert!(!thick.thin_sample);
    }

    #[test]
    fn every_method_and_level_appears_in_a_profile() {
        // A panel that silently omits one would make two methods look like
        // agreement.
        let built = profile(&sample(500, 0.0, 0.02), 252.0);

        for confidence in [0.95, 0.99] {
            for method in [VarMethod::Historical, VarMethod::Parametric] {
                assert!(
                    built
                        .estimates
                        .iter()
                        .any(|e| e.method == method && e.confidence == confidence),
                    "{method:?} at {confidence} is missing"
                );
            }
        }
    }

    #[test]
    fn drawdown_measures_peak_to_trough_not_first_to_last() {
        // A series that falls hard and fully recovers has a real drawdown,
        // and a first-to-last measure would report none.
        let returns = vec![0.5, -0.5, -0.2, 1.5];
        let drawdown = max_drawdown(&returns);

        // 1.5 peak, down to 1.5*0.5*0.8 = 0.6, a 60% fall.
        assert!((drawdown - 0.6).abs() < 1e-9, "{drawdown}");
    }

    #[test]
    fn a_series_that_only_rises_has_no_drawdown() {
        assert_eq!(max_drawdown(&[0.01, 0.02, 0.03]), 0.0);
        assert_eq!(max_drawdown(&[]), 0.0);
    }

    #[test]
    fn volatility_is_annualised_by_the_periods_given() {
        // Passing the wrong period count scales the answer by the square
        // root of the ratio -- large, and silent.
        let returns = sample(1_000, 0.0, 0.01);

        let daily = volatility(&returns, 252.0);
        let hourly = volatility(&returns, 8_760.0);

        assert!((daily - 0.01 * 252f64.sqrt()).abs() < 0.005, "{daily}");
        assert!(hourly > daily);
    }

    #[test]
    fn nonsense_input_produces_nothing_rather_than_a_number() {
        assert!(historical(&[], 0.95).is_none());
        assert!(parametric(&[0.01], 0.95).is_none());
        // A confidence level outside the range has no quantile to report.
        assert!(historical(&[0.01, -0.02], 1.5).is_none());
        assert!(historical(&[0.01, -0.02], 0.2).is_none());
        // All-NaN is empty once filtered.
        assert!(historical(&[f64::NAN, f64::NAN], 0.95).is_none());
    }
}
