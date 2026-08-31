//! Classical time-series models: an autoregressive mean and a GARCH variance.
//!
//! These are here for a specific reason, and it is not that they beat the
//! heuristics at guessing direction — they mostly do not. It is that they are
//! the only members of the ensemble that estimate *how wrong they are likely
//! to be* from the data rather than from a constant.
//!
//! Every other predictor sizes its prediction interval from a hand-tuned
//! width scaled by a confidence score. That produces an interval which is the
//! same shape in a dead-calm market and a panic, which is the single largest
//! way a forecast display misleads: the band looks equally trustworthy in
//! both. GARCH's whole subject is that volatility clusters — a violent day is
//! followed by violent days — so the band it produces widens when the market
//! is actually moving, and narrows when it is not.
//!
//! # What these are not
//!
//! An AR model fitted to daily equity returns will find almost nothing. That
//! is the correct result, not a bug: if a linear function of the last few
//! returns predicted the next one, it would have been arbitraged away. The
//! coefficients come back near zero and the forecast is near zero, and the
//! model earns its place through the variance, not the mean.

use serde::{Deserialize, Serialize};

/// A fitted autoregressive model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArModel {
    /// The constant term — the series' unconditional mean, scaled.
    pub intercept: f64,
    /// Coefficients, most recent lag first.
    pub coefficients: Vec<f64>,
    /// Variance of the residuals: what the model could not explain.
    pub residual_variance: f64,
    /// `1 - residual_variance / sample_variance`. Near zero, and frequently
    /// negative out of sample, is the honest result on financial returns.
    pub explained_fraction: f64,
}

impl ArModel {
    /// The model's forecast for the next `steps` values, chained.
    ///
    /// Each step feeds its own output back in, which is what an AR forecast
    /// is. Because the coefficients are small, the chain decays to the mean
    /// quickly — a long horizon converges on the unconditional mean rather
    /// than extrapolating a trend forever, which is the behaviour that keeps
    /// this from producing absurd multi-week projections.
    pub fn forecast(&self, history: &[f64], steps: usize) -> Vec<f64> {
        let order = self.coefficients.len();
        if order == 0 || history.len() < order {
            return vec![self.intercept; steps];
        }

        // Most recent first, so it lines up with `coefficients`.
        let mut recent: Vec<f64> = history[history.len() - order..]
            .iter()
            .rev()
            .copied()
            .collect();

        let mut out = Vec::with_capacity(steps);
        for _ in 0..steps {
            let next = self.intercept
                + self
                    .coefficients
                    .iter()
                    .zip(recent.iter())
                    .map(|(coefficient, value)| coefficient * value)
                    .sum::<f64>();
            out.push(next);
            recent.insert(0, next);
            recent.pop();
        }
        out
    }

    /// The sum of the forecasts over `steps`, which for a return series is
    /// the cumulative expected move.
    pub fn cumulative_forecast(&self, history: &[f64], steps: usize) -> f64 {
        self.forecast(history, steps).iter().sum()
    }
}

/// Fit an AR(`order`) model by Yule-Walker.
///
/// Yule-Walker rather than least squares: it solves from the autocorrelation
/// function through Levinson-Durbin recursion, which is stable, has no matrix
/// inversion to go singular, and is guaranteed to produce a stationary model.
/// A least-squares fit on a near-unit-root series can return coefficients
/// summing above one, and the chained forecast then diverges instead of
/// decaying — on a price series that means a projection heading to infinity.
///
/// Returns `None` when there is not enough data to estimate `order` lags.
pub fn fit_ar(series: &[f64], order: usize) -> Option<ArModel> {
    let order = order.max(1);
    // Ten observations per parameter is the usual floor; below it the
    // coefficients are noise dressed as a model.
    if series.len() < order * 10 {
        return None;
    }

    let mean = series.iter().sum::<f64>() / series.len() as f64;
    let centered: Vec<f64> = series.iter().map(|value| value - mean).collect();

    let autocovariance = |lag: usize| -> f64 {
        centered
            .iter()
            .zip(centered.iter().skip(lag))
            .map(|(left, right)| left * right)
            .sum::<f64>()
            / centered.len() as f64
    };

    let variance = autocovariance(0);
    if variance < f64::EPSILON {
        // A series that never moves has no autoregression to find.
        return None;
    }

    let correlations: Vec<f64> = (0..=order)
        .map(|lag| autocovariance(lag) / variance)
        .collect();

    // Levinson-Durbin.
    let mut coefficients = vec![0.0; order];
    let mut error: f64 = 1.0;
    for level in 0..order {
        let mut reflection = correlations[level + 1];
        for index in 0..level {
            reflection -= coefficients[index] * correlations[level - index];
        }
        if error.abs() < f64::EPSILON {
            break;
        }
        reflection /= error;

        let previous = coefficients.clone();
        coefficients[level] = reflection;
        for index in 0..level {
            coefficients[index] = previous[index] - reflection * previous[level - 1 - index];
        }
        error *= 1.0 - reflection * reflection;
        if error <= 0.0 {
            // Numerically at the stationarity boundary; stop rather than
            // continue into coefficients that would make the chain diverge.
            break;
        }
    }

    let residual_variance = variance * error.max(0.0);

    // The intercept that reproduces the series' mean: mu * (1 - sum(phi)).
    let coefficient_sum: f64 = coefficients.iter().sum();
    let intercept = mean * (1.0 - coefficient_sum);

    Some(ArModel {
        intercept,
        coefficients,
        residual_variance,
        explained_fraction: 1.0 - residual_variance / variance,
    })
}

/// A fitted GARCH(1,1): `variance[t] = omega + alpha*shock[t-1]^2 + beta*variance[t-1]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GarchModel {
    pub omega: f64,
    /// How much a fresh shock moves the variance.
    pub alpha: f64,
    /// How much of yesterday's variance carries into today.
    pub beta: f64,
    /// The variance the process reverts to: `omega / (1 - alpha - beta)`.
    pub long_run_variance: f64,
    /// The variance for the *next* bar, given everything observed.
    pub current_variance: f64,
    /// Log-likelihood at the fitted parameters, for comparing fits.
    pub log_likelihood: f64,
}

impl GarchModel {
    /// Volatility for the next bar — the square root of the conditional
    /// variance, in the same units as the returns it was fitted to.
    pub fn current_volatility(&self) -> f64 {
        self.current_variance.max(0.0).sqrt()
    }

    /// Volatility of the *cumulative* return over `steps` bars.
    ///
    /// The per-step variances are summed and then rooted, not the volatilities
    /// added. Adding volatilities would overstate a ten-bar band by roughly
    /// three times — the square-root-of-time rule exists because independent
    /// variances add and standard deviations do not.
    ///
    /// Persistence makes this differ from `volatility * sqrt(steps)` in the
    /// way that matters: after a shock, the near bars carry the elevated
    /// variance and the far ones decay toward the long-run level, so the band
    /// widens fast and then flattens rather than growing forever at today's
    /// panic rate.
    pub fn horizon_volatility(&self, steps: usize) -> f64 {
        if steps == 0 {
            return 0.0;
        }
        let persistence = (self.alpha + self.beta).clamp(0.0, 0.9999);
        let mut variance = self.current_variance;
        let mut total = 0.0;
        for _ in 0..steps {
            total += variance;
            variance = self.long_run_variance + persistence * (variance - self.long_run_variance);
        }
        total.max(0.0).sqrt()
    }

    /// How much above or below its own long-run level the market is right
    /// now. 1.0 is normal; 2.0 means twice the usual variance.
    pub fn stress_ratio(&self) -> f64 {
        if self.long_run_variance < f64::EPSILON {
            return 1.0;
        }
        self.current_variance / self.long_run_variance
    }
}

/// Fit a GARCH(1,1) to a return series.
///
/// Fitted by a grid search over `(alpha, beta)` with `omega` pinned by
/// variance targeting — `omega = sample_variance * (1 - alpha - beta)` — so
/// the model's long-run variance always equals the sample's by construction.
///
/// Variance targeting is not a shortcut around a hard optimisation; it is the
/// standard way to fit these, and it removes the failure mode that matters
/// here. An unconstrained three-parameter search on a few hundred returns can
/// land on a fit whose implied long-run volatility is nothing like the
/// observed one, and that fit produces a confident-looking band around the
/// wrong centre. A coarse-then-fine grid is deterministic, cannot fail to
/// converge, and costs microseconds at this size.
pub fn fit_garch(returns: &[f64]) -> Option<GarchModel> {
    // Below this the likelihood surface is flat enough that the fit is
    // arbitrary, and an arbitrary volatility model is worse than none.
    if returns.len() < 60 {
        return None;
    }

    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    let shocks: Vec<f64> = returns.iter().map(|value| value - mean).collect();
    let sample_variance =
        shocks.iter().map(|value| value * value).sum::<f64>() / shocks.len() as f64;
    if sample_variance < f64::EPSILON {
        return None;
    }

    let mut best: Option<GarchModel> = None;

    // Coarse pass, then a fine pass around the winner. The bounds are the
    // conventional ones for financial returns: alpha rarely exceeds 0.3, and
    // persistence below 1 is required for the process to be stationary at all.
    let evaluate = |alpha: f64, beta: f64, best: &mut Option<GarchModel>| {
        if alpha <= 0.0 || beta < 0.0 || alpha + beta >= 0.999 {
            return;
        }
        let omega = sample_variance * (1.0 - alpha - beta);
        if omega <= 0.0 {
            return;
        }

        let mut variance = sample_variance;
        let mut log_likelihood = 0.0;
        for shock in &shocks {
            if variance < 1e-14 {
                return;
            }
            // Gaussian log-likelihood, constant term dropped: it does not
            // depend on the parameters and only shifts every candidate
            // equally.
            log_likelihood += -(variance.ln() + shock * shock / variance);
            variance = omega + alpha * shock * shock + beta * variance;
        }

        if !log_likelihood.is_finite() {
            return;
        }

        let better = best
            .as_ref()
            .map(|current| log_likelihood > current.log_likelihood)
            .unwrap_or(true);
        if better {
            *best = Some(GarchModel {
                omega,
                alpha,
                beta,
                long_run_variance: sample_variance,
                // `variance` now holds the one-step-ahead forecast: the loop
                // updated it past the final observation.
                current_variance: variance,
                log_likelihood,
            });
        }
    };

    for alpha_step in 1..=15 {
        let alpha = alpha_step as f64 * 0.02;
        for beta_step in 0..=19 {
            evaluate(alpha, beta_step as f64 * 0.05, &mut best);
        }
    }

    let coarse = best.clone()?;
    for alpha_step in -4..=4 {
        let alpha = coarse.alpha + alpha_step as f64 * 0.005;
        for beta_step in -4..=4 {
            evaluate(alpha, coarse.beta + beta_step as f64 * 0.0125, &mut best);
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::{fit_ar, fit_garch};

    /// A deterministic pseudo-random stream, so tests are reproducible.
    ///
    /// Centred on zero: `state >> 33` is 31 bits, so dividing by 2^30 puts it
    /// in [0, 2) and subtracting one gives [-1, 1). Dividing by 2^31 instead
    /// would produce a stream that is *always negative*, which every test
    /// below would still pass — with a mean nothing like zero, silently
    /// changing what they measure.
    fn noise(count: usize, seed: u64) -> Vec<f64> {
        let mut state = seed;
        let draw = |state: &mut u64| {
            *state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((*state >> 33) as f64 / (1u64 << 30) as f64) - 1.0
        };
        (0..count)
            .map(|_| {
                // Two draws averaged, so the result is closer to normal than
                // a single uniform — GARCH's likelihood assumes normality.
                (draw(&mut state) + draw(&mut state)) / 2.0
            })
            .collect()
    }

    /// The level an AR model settles on: `intercept / (1 - sum(phi))`.
    fn unconditional_mean(model: &super::ArModel) -> f64 {
        let sum: f64 = model.coefficients.iter().sum();
        if (1.0 - sum).abs() < 1e-9 {
            return 0.0;
        }
        model.intercept / (1.0 - sum)
    }

    #[test]
    fn ar_recovers_a_coefficient_it_was_given() {
        // An AR(1) built with phi = 0.7 must be fitted back at roughly 0.7.
        // If this drifts, every forecast built on the model is wrong by a
        // factor nothing else would reveal.
        let shocks = noise(2_000, 42);
        let mut series: Vec<f64> = vec![0.0];
        for shock in &shocks {
            let previous = *series.last().unwrap();
            series.push(0.7 * previous + shock * 0.1);
        }

        let model = fit_ar(&series, 1).expect("2000 points is plenty");
        assert!(
            (model.coefficients[0] - 0.7).abs() < 0.08,
            "recovered {}",
            model.coefficients[0]
        );
    }

    #[test]
    fn ar_finds_nothing_in_white_noise() {
        // The honest result. A model claiming to explain independent draws is
        // overfitting, and on returns that is the normal case.
        let model = fit_ar(&noise(2_000, 7), 3).unwrap();
        for coefficient in &model.coefficients {
            assert!(coefficient.abs() < 0.12, "found {coefficient} in noise");
        }
        assert!(model.explained_fraction.abs() < 0.05);
    }

    #[test]
    fn an_ar_forecast_decays_toward_the_mean_rather_than_extrapolating() {
        // The property that stops a long horizon producing an absurd
        // projection: chained forecasts converge, they do not run away.
        let shocks = noise(1_000, 11);
        let mut series: Vec<f64> = vec![0.0];
        for shock in &shocks {
            let previous = *series.last().unwrap();
            series.push(0.6 * previous + shock * 0.1);
        }

        let model = fit_ar(&series, 2).unwrap();
        let path = model.forecast(&series, 40);

        // It converges on the series' own level, which is not necessarily
        // zero. Asserting it shrinks toward zero would be asserting something
        // the model never claimed.
        let level = unconditional_mean(&model);
        assert!(
            (path[39] - level).abs() < (path[0] - level).abs(),
            "forecast diverged from its level {level}: {} -> {}",
            path[0],
            path[39]
        );
    }

    #[test]
    fn ar_declines_to_fit_a_series_that_cannot_support_it() {
        assert!(fit_ar(&[1.0, 2.0, 3.0], 4).is_none());
        assert!(fit_ar(&[5.0; 500], 2).is_none(), "a flat series has no AR");
    }

    #[test]
    fn ar_coefficients_stay_inside_the_stationary_region() {
        // Yule-Walker guarantees this and least squares does not. A sum above
        // one makes the chained forecast diverge — on a price series, a
        // projection heading to infinity.
        let mut series: Vec<f64> = vec![0.0];
        for shock in noise(1_000, 3) {
            // A near-unit-root series: the case that breaks a naive fit.
            let previous = *series.last().unwrap();
            series.push(0.98 * previous + shock * 0.05);
        }
        let model = fit_ar(&series, 4).unwrap();
        assert!(
            model.coefficients.iter().sum::<f64>() < 1.0,
            "coefficients summed to {}",
            model.coefficients.iter().sum::<f64>()
        );
    }

    #[test]
    fn garch_long_run_variance_matches_the_sample() {
        // Variance targeting makes this true by construction, and the reason
        // it is worth pinning: an unconstrained fit can land on a long-run
        // volatility nothing like the observed one and still look confident.
        let returns: Vec<f64> = noise(500, 99).iter().map(|value| value * 0.02).collect();
        let model = fit_garch(&returns).unwrap();

        let mean = returns.iter().sum::<f64>() / returns.len() as f64;
        let sample = returns
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / returns.len() as f64;
        assert!((model.long_run_variance - sample).abs() < 1e-12);
    }

    #[test]
    fn garch_reads_a_calm_market_as_calmer_than_its_own_average() {
        // The behaviour the model exists for. A quiet tail must produce a
        // conditional variance below the long-run one, and a violent tail one
        // above it — a constant-volatility model cannot tell them apart.
        let mut returns: Vec<f64> = noise(300, 5).iter().map(|value| value * 0.03).collect();
        returns.extend(noise(120, 6).iter().map(|value| value * 0.001));

        let model = fit_garch(&returns).unwrap();
        assert!(
            model.stress_ratio() < 1.0,
            "a quiet tail read as stressed: {}",
            model.stress_ratio()
        );
    }

    #[test]
    fn garch_reads_a_violent_market_as_stressed() {
        let mut returns: Vec<f64> = noise(300, 5).iter().map(|value| value * 0.005).collect();
        returns.extend(noise(60, 8).iter().map(|value| value * 0.06));

        let model = fit_garch(&returns).unwrap();
        assert!(
            model.stress_ratio() > 1.5,
            "a violent tail read as calm: {}",
            model.stress_ratio()
        );
        // And the band it implies has to be wider than the calm case's.
        let calm: Vec<f64> = noise(360, 5).iter().map(|value| value * 0.005).collect();
        let calm_model = fit_garch(&calm).unwrap();
        assert!(model.current_volatility() > calm_model.current_volatility() * 2.0);
    }

    #[test]
    fn horizon_volatility_grows_with_the_square_root_of_time_not_linearly() {
        // Summing volatilities instead of variances would overstate a ten-bar
        // band by about three times.
        let returns: Vec<f64> = noise(500, 21).iter().map(|value| value * 0.01).collect();
        let model = fit_garch(&returns).unwrap();

        let one = model.horizon_volatility(1);
        let ten = model.horizon_volatility(10);
        let ratio = ten / one;
        assert!(
            (2.0..5.0).contains(&ratio),
            "ten bars was {ratio}x one bar; sqrt(10) is about 3.16"
        );
    }

    #[test]
    fn a_shock_widens_the_near_band_faster_than_the_far_one() {
        // Persistence decaying toward the long-run level is what stops a
        // panic being extrapolated forward forever.
        let mut returns: Vec<f64> = noise(400, 13).iter().map(|value| value * 0.004).collect();
        returns.extend(noise(20, 14).iter().map(|value| value * 0.08));

        let model = fit_garch(&returns).unwrap();
        // Per-bar volatility over the first five bars against bars 45-50: the
        // stressed near term has to be the wider of the two.
        let near = model.horizon_volatility(5) / 5f64.sqrt();
        let far = (model.horizon_volatility(50).powi(2) - model.horizon_volatility(45).powi(2))
            .sqrt()
            / 5f64.sqrt();
        assert!(near > far, "near {near} should exceed far {far}");
    }

    #[test]
    fn garch_declines_to_fit_what_it_cannot() {
        assert!(fit_garch(&[0.01; 10]).is_none(), "too short");
        assert!(fit_garch(&[0.0; 200]).is_none(), "no variance to model");
    }

    #[test]
    fn horizon_volatility_of_zero_steps_is_zero() {
        let returns: Vec<f64> = noise(200, 1).iter().map(|value| value * 0.01).collect();
        let model = fit_garch(&returns).unwrap();
        assert_eq!(model.horizon_volatility(0), 0.0);
    }
}
