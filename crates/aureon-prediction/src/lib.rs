pub mod attribution;
pub mod distribution;
pub mod forecast;
pub mod news_context;
pub mod scorecard;
pub mod statistical;
pub mod weighting;

pub use forecast::{
    ChartForecast, ForecastCandle, ForecastEngine, ForecastNarrative, ForecastPoint,
    ForecastScenario,
};
pub use news_context::{apply_news_context, NewsAdjustment, NewsContext};

use aureon_core::{
    candle_closes_to_f64, candle_volumes_to_f64, AiPrediction, Candle, DirectionalProbabilities,
    InstrumentId, PredictionInterval, SignalDirection,
};
use aureon_regime::{RegimeAssessment, RegimeLabel};
use chrono::Utc;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use statistical::{fit_ar, fit_garch};
use std::{fmt, str::FromStr};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub struct PredictionInput {
    pub instrument: InstrumentId,
    pub candles: Vec<Candle>,
    pub horizon_minutes: u32,
    pub regime: RegimeAssessment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PredictionModelKey {
    Ensemble,
    Baseline,
    Momentum,
    MeanReversion,
    RegimeAware,
    Statistical,
}

impl PredictionModelKey {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ensemble => "ensemble-v1",
            Self::Baseline => "baseline-v2",
            Self::Momentum => "momentum-v1",
            Self::MeanReversion => "mean-reversion-v1",
            Self::RegimeAware => "regime-aware-v1",
            Self::Statistical => "statistical-v1",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Ensemble => "Ensemble",
            Self::Baseline => "Baseline",
            Self::Momentum => "Momentum",
            Self::MeanReversion => "Mean Reversion",
            Self::RegimeAware => "Regime Aware",
            Self::Statistical => "Statistical (AR + GARCH)",
        }
    }

    pub fn all() -> [Self; 6] {
        [
            Self::Ensemble,
            Self::Baseline,
            Self::Momentum,
            Self::MeanReversion,
            Self::RegimeAware,
            Self::Statistical,
        ]
    }
}

impl fmt::Display for PredictionModelKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PredictionModelKey {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "ensemble" | "ensemble-v1" => Ok(Self::Ensemble),
            "baseline" | "baseline-v2" => Ok(Self::Baseline),
            "momentum" | "momentum-v1" => Ok(Self::Momentum),
            "mean_reversion" | "mean-reversion" | "mean-reversion-v1" => Ok(Self::MeanReversion),
            "regime_aware" | "regime-aware" | "regime-aware-v1" => Ok(Self::RegimeAware),
            "statistical" | "statistical-v1" | "arima" | "garch" => Ok(Self::Statistical),
            _ => Err("unsupported prediction model"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelPredictionCandidate {
    pub model_key: String,
    pub display_name: String,
    /// The weight actually used, after any measured adjustment.
    pub weight: f64,
    /// The regime prior, before the record was applied. Sent alongside
    /// `weight` so a reader can see *that* a model was demoted and by how
    /// much, rather than only seeing a number that is smaller than it used
    /// to be for no visible reason.
    pub prior_weight: f64,
    /// How the model's own record moved its weight. `None` when nothing has
    /// been measured — which is different from a record that measured out at
    /// exactly neutral, and the two must not look alike.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<weighting::ModelSkill>,
    pub prediction: AiPrediction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnsembleConsensus {
    pub dominant_signal: SignalDirection,
    pub agreement_score: f64,
    pub disagreement_score: f64,
    pub bullish_probability: f64,
    pub neutral_probability: f64,
    pub bearish_probability: f64,
    pub active_models: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PredictionComparison {
    pub primary_model: String,
    pub ensemble_prediction: AiPrediction,
    pub consensus: EnsembleConsensus,
    pub candidates: Vec<ModelPredictionCandidate>,
}

/// How hard disagreement pulls the ensemble's expected return toward zero.
///
/// Public because [`crate::attribution`] has to apply the same figure to
/// explain the same number. Two copies would let the explanation drift from
/// the forecast without anything failing.
pub const DISAGREEMENT_RETURN_DAMPING: f64 = 0.18;

pub struct BaselinePredictor;
pub struct MomentumPredictor;
pub struct MeanReversionPredictor;
pub struct RegimeAwarePredictor;
pub struct StatisticalPredictor;
pub struct MultiModelPredictor;

impl BaselinePredictor {
    pub fn predict(input: PredictionInput) -> AiPrediction {
        let closes = candle_closes_to_f64(&input.candles);
        let volumes = candle_volumes_to_f64(&input.candles);

        let short_momentum = window_return(&closes, 3);
        let medium_momentum = window_return(&closes, 8);
        let long_momentum = window_return(&closes, 16);
        let momentum_alignment = aligned_signals(&[
            short_momentum,
            medium_momentum,
            long_momentum,
            input.regime.trend_score,
        ]);
        let volume_ratio = recent_vs_prior_average(&volumes, 4, 12);
        let volume_confirmation =
            ((volume_ratio - 1.0) * short_momentum.signum()).clamp(-0.02, 0.02);
        let volatility_penalty = (input.regime.volatility_score * 1.8).clamp(0.0, 0.06);

        let regime_bias = match input.regime.label {
            RegimeLabel::Bull => 0.010,
            RegimeLabel::Bear => -0.010,
            RegimeLabel::Range => 0.0,
            RegimeLabel::HighVolatility => -0.008,
            RegimeLabel::Panic => -0.025,
        };

        let expected_return = (short_momentum * 0.36
            + medium_momentum * 0.28
            + long_momentum * 0.12
            + input.regime.trend_score * 0.22
            + volume_confirmation * 0.12
            + regime_bias
            - volatility_penalty)
            .clamp(-0.25, 0.25);

        let confidence = (0.38
            + input.regime.confidence * 0.22
            + short_momentum.abs().min(0.08) * 1.3
            + medium_momentum.abs().min(0.08) * 1.0
            + momentum_alignment * 0.14
            + volume_ratio.clamp(0.8, 1.3) * 0.06
            - input.regime.volatility_score.min(0.08) * 2.0)
            .clamp(0.05, 0.99);

        let uncertainty =
            (1.0 - confidence + input.regime.volatility_score * 0.35).clamp(0.01, 0.95);

        build_prediction(
            &input.instrument,
            input.horizon_minutes,
            "baseline-v2",
            expected_return,
            confidence,
            uncertainty,
            0.95,
        )
    }
}

impl MomentumPredictor {
    pub fn predict(input: PredictionInput) -> AiPrediction {
        let closes = candle_closes_to_f64(&input.candles);
        let short = window_return(&closes, 4);
        let medium = window_return(&closes, 10);
        let long = window_return(&closes, 24);
        let trend_strength = aligned_signals(&[short, medium, long, input.regime.trend_score]);

        let expected_return =
            (short * 0.50 + medium * 0.30 + long * 0.15 + input.regime.trend_score * 0.15
                - input.regime.volatility_score * 0.9)
                .clamp(-0.18, 0.18);
        let confidence = (0.34
            + trend_strength * 0.30
            + short.abs().min(0.06) * 1.4
            + medium.abs().min(0.08) * 0.8
            - input.regime.volatility_score * 1.2)
            .clamp(0.05, 0.95);
        let uncertainty =
            (1.0 - confidence + input.regime.volatility_score * 0.25).clamp(0.02, 0.95);

        build_prediction(
            &input.instrument,
            input.horizon_minutes,
            "momentum-v1",
            expected_return,
            confidence,
            uncertainty,
            0.92,
        )
    }
}

impl MeanReversionPredictor {
    pub fn predict(input: PredictionInput) -> AiPrediction {
        let closes = candle_closes_to_f64(&input.candles);
        let last = closes.last().copied().unwrap_or(0.0);
        let fast_avg = trailing_average(&closes, 5);
        let slow_avg = trailing_average(&closes, 16);
        let distance_from_fast = pct_distance(last, fast_avg).clamp(-0.12, 0.12);
        let distance_from_slow = pct_distance(last, slow_avg).clamp(-0.16, 0.16);
        let reversion_bias = -(distance_from_fast * 0.55 + distance_from_slow * 0.35);
        let range_bonus = if matches!(input.regime.label, RegimeLabel::Range) {
            0.10
        } else {
            0.0
        };

        let expected_return = (reversion_bias * 0.70 + input.regime.trend_score * -0.15
            - input.regime.volatility_score * 0.35)
            .clamp(-0.12, 0.12);
        let confidence = (0.28
            + distance_from_fast.abs().min(0.08) * 2.0
            + distance_from_slow.abs().min(0.10) * 1.0
            + range_bonus
            - input.regime.volatility_score * 0.8)
            .clamp(0.05, 0.90);
        let uncertainty =
            (1.0 - confidence + input.regime.volatility_score * 0.20).clamp(0.03, 0.95);

        build_prediction(
            &input.instrument,
            input.horizon_minutes,
            "mean-reversion-v1",
            expected_return,
            confidence,
            uncertainty,
            0.90,
        )
    }
}

impl RegimeAwarePredictor {
    pub fn predict(input: PredictionInput) -> AiPrediction {
        let closes = candle_closes_to_f64(&input.candles);
        let short = window_return(&closes, 3);
        let long = window_return(&closes, 20);

        let regime_bias = match input.regime.label {
            RegimeLabel::Bull => 0.018,
            RegimeLabel::Bear => -0.018,
            RegimeLabel::Range => 0.0,
            RegimeLabel::HighVolatility => -0.010,
            RegimeLabel::Panic => -0.035,
        };
        let expected_return =
            (regime_bias + input.regime.trend_score * 0.45 + short * 0.20 + long * 0.10)
                .clamp(-0.22, 0.22);
        let confidence = (0.32
            + input.regime.confidence * 0.35
            + input.regime.trend_score.abs().min(0.10) * 1.0
            - input.regime.volatility_score * 1.0)
            .clamp(0.05, 0.95);
        let uncertainty =
            (1.0 - confidence + input.regime.volatility_score * 0.30).clamp(0.02, 0.95);

        build_prediction(
            &input.instrument,
            input.horizon_minutes,
            "regime-aware-v1",
            expected_return,
            confidence,
            uncertainty,
            0.94,
        )
    }
}

impl StatisticalPredictor {
    /// The number of AR lags fitted.
    ///
    /// Three, not thirty. On daily returns almost every lag is noise, and
    /// each extra one is another chance to fit some. Yule-Walker keeps the
    /// result stationary regardless, but a model with thirty near-zero
    /// coefficients still produces a forecast that is thirty pieces of noise
    /// added together.
    const AR_ORDER: usize = 3;

    /// Bars of history before the fit is worth attempting.
    ///
    /// GARCH needs enough observations for its likelihood surface to have a
    /// maximum worth finding; below this the fit is arbitrary, and an
    /// arbitrary volatility model is worse than falling back to the heuristic.
    const MINIMUM_BARS: usize = 90;

    /// A forecast whose mean comes from AR and whose interval comes from GARCH.
    ///
    /// The two halves are not equally load-bearing and the code should not
    /// pretend otherwise. The AR mean is heavily damped, because a linear
    /// function of the last three returns predicting the next one is exactly
    /// the pattern that would have been arbitraged away — the coefficients
    /// come back near zero and the honest forecast is near zero. The GARCH
    /// interval is the part that earns its place: it is the only member of
    /// the ensemble whose band is measured from the data rather than scaled
    /// from a constant, so it is the only one that is genuinely wider in a
    /// panic than in a calm week.
    pub fn predict(input: PredictionInput) -> AiPrediction {
        let closes = candle_closes_to_f64(&input.candles);
        let returns = simple_returns(&closes);

        // Bars, not minutes: the models are fitted to a return per bar, and
        // the horizon has to be expressed in the same unit or the band is
        // scaled by a factor of the timeframe.
        let steps = horizon_in_bars(&input);

        let ar = (returns.len() >= Self::MINIMUM_BARS)
            .then(|| fit_ar(&returns, Self::AR_ORDER))
            .flatten();
        let garch = (returns.len() >= Self::MINIMUM_BARS)
            .then(|| fit_garch(&returns))
            .flatten();

        // Damped hard. An AR fit on returns that produced a large forecast
        // would be describing a pattern that should not survive in a liquid
        // market, and treating it at face value is how a statistical model
        // ends up the most confident member of an ensemble on the strength of
        // having overfitted.
        let ar_mean = ar
            .as_ref()
            .map(|model| model.cumulative_forecast(&returns, steps))
            .unwrap_or(0.0);
        let expected_return = (ar_mean * 0.5).clamp(-0.10, 0.10);

        // The band, straight from the conditional variance.
        let horizon_volatility = garch
            .as_ref()
            .map(|model| model.horizon_volatility(steps))
            // Without a fit, the realized volatility the regime detector
            // already measured, grown by the square root of time.
            .unwrap_or_else(|| input.regime.volatility_score * (steps as f64).sqrt());

        // Confidence falls as the band widens relative to the move being
        // forecast. A model that expects a 0.5% move with a 6% band is not
        // confident, whatever its coefficients say, and this is the one
        // member of the ensemble that can state that from measurement.
        let signal_to_noise = if horizon_volatility > f64::EPSILON {
            (expected_return.abs() / horizon_volatility).clamp(0.0, 1.0)
        } else {
            0.0
        };

        // Stress above the instrument's own long-run level cuts confidence
        // further: the fit describes a market that is currently behaving
        // unlike the one it was fitted on.
        let stress = garch
            .as_ref()
            .map(|model| model.stress_ratio())
            .unwrap_or(1.0);
        let stress_penalty = ((stress - 1.0).max(0.0) * 0.12).min(0.25);

        let has_fit = ar.is_some() && garch.is_some();
        let confidence = if has_fit {
            (0.34 + signal_to_noise * 0.34 - stress_penalty).clamp(0.05, 0.88)
        } else {
            // No fit is not a neutral forecast — it is a forecast with
            // nothing behind it, and it must not carry the confidence of one
            // that does.
            0.12
        };

        let uncertainty = (1.0 - confidence + (stress - 1.0).max(0.0) * 0.10).clamp(0.02, 0.96);

        let mut prediction = build_prediction(
            &input.instrument,
            input.horizon_minutes,
            PredictionModelKey::Statistical.as_str(),
            expected_return,
            confidence,
            uncertainty,
            0.95,
        );

        // Overwrite the heuristic interval `build_prediction` produced with
        // the measured one. 1.645 sigma is the 90% two-sided band, matching
        // what the chart shades; the confidence level is restated so nothing
        // downstream has to infer it.
        if garch.is_some() {
            let half_width = horizon_volatility * 1.645;
            prediction.interval = PredictionInterval {
                lower_bound: decimal_from_f64(expected_return - half_width),
                upper_bound: decimal_from_f64(expected_return + half_width),
                confidence_level: 0.90,
            };
        }

        prediction
    }

    /// The conditional volatility of this instrument over `steps` bars, when
    /// one can be measured.
    ///
    /// Exposed so the ensemble can widen its own interval by a figure taken
    /// from the data rather than from a constant, without refitting.
    pub fn horizon_volatility(candles: &[Candle], steps: usize) -> Option<f64> {
        let returns = simple_returns(&candle_closes_to_f64(candles));
        if returns.len() < Self::MINIMUM_BARS {
            return None;
        }
        Some(fit_garch(&returns)?.horizon_volatility(steps.max(1)))
    }
}

/// Simple returns between consecutive closes.
fn simple_returns(closes: &[f64]) -> Vec<f64> {
    closes
        .windows(2)
        .filter(|pair| pair[0].abs() > f64::EPSILON)
        .map(|pair| (pair[1] - pair[0]) / pair[0])
        .filter(|value| value.is_finite())
        .collect()
}

/// The horizon expressed in bars of the series being modelled.
///
/// Inferred from the spacing of the candles themselves rather than passed in.
/// The alternative — assuming daily — would scale an hourly forecast's band
/// by about five, and the error would be invisible: the band would simply
/// look reasonable and be wrong.
fn horizon_in_bars(input: &PredictionInput) -> usize {
    let minutes_per_bar = input
        .candles
        .windows(2)
        .last()
        .map(|pair| (pair[1].timestamp - pair[0].timestamp).num_minutes())
        .filter(|minutes| *minutes > 0)
        .unwrap_or(1_440);

    ((input.horizon_minutes as i64 / minutes_per_bar).max(1) as usize).min(500)
}

impl MultiModelPredictor {
    /// Compare every model using the regime prior alone.
    ///
    /// Kept as the plain entry point because most callers — a backtest, an
    /// arena run — deliberately want the prior. Scoring a model against a
    /// weighting derived from its own past scores would let a track record
    /// leak into the measurement of that track record.
    pub fn compare(input: PredictionInput) -> PredictionComparison {
        Self::compare_with_skills(input, &weighting::SkillTable::default())
    }

    /// Compare every model, letting each one's measured record adjust its
    /// weight.
    pub fn compare_with_skills(
        input: PredictionInput,
        skills: &weighting::SkillTable,
    ) -> PredictionComparison {
        let baseline = BaselinePredictor::predict(input.clone());
        let momentum = MomentumPredictor::predict(input.clone());
        let mean_reversion = MeanReversionPredictor::predict(input.clone());
        let regime = RegimeAwarePredictor::predict(input.clone());
        let statistical = StatisticalPredictor::predict(input.clone());

        let build = |key: PredictionModelKey, prediction: AiPrediction| {
            let prior = model_weight(key.as_str(), input.regime.label);
            let skill = skills.get(key.as_str());
            // The prior is a belief about which model suits this regime; the
            // multiplier is what the record says about whether that belief
            // has held. Both are reported.
            let weight = (prior * skill.multiplier).max(0.0);
            ModelPredictionCandidate {
                model_key: key.to_string(),
                display_name: key.display_name().to_string(),
                weight,
                prior_weight: prior,
                skill: (skill.basis != weighting::SkillBasis::Prior).then_some(skill),
                prediction,
            }
        };

        let candidates = vec![
            build(PredictionModelKey::Baseline, baseline),
            build(PredictionModelKey::Momentum, momentum),
            build(PredictionModelKey::MeanReversion, mean_reversion),
            build(PredictionModelKey::RegimeAware, regime),
            build(PredictionModelKey::Statistical, statistical),
        ];

        let total_weight = candidates
            .iter()
            .map(|item| item.weight.max(0.0))
            .sum::<f64>()
            .max(1e-6);
        let bullish = candidates
            .iter()
            .map(|item| item.prediction.probabilities.bullish * item.weight)
            .sum::<f64>()
            / total_weight;
        let neutral = candidates
            .iter()
            .map(|item| item.prediction.probabilities.neutral * item.weight)
            .sum::<f64>()
            / total_weight;
        let bearish = candidates
            .iter()
            .map(|item| item.prediction.probabilities.bearish * item.weight)
            .sum::<f64>()
            / total_weight;

        let total_probability = (bullish + neutral + bearish).max(1e-6);
        let normalized_bullish = bullish / total_probability;
        let normalized_neutral = neutral / total_probability;
        let normalized_bearish = bearish / total_probability;

        let agreement_score =
            dominant_probability(normalized_bullish, normalized_neutral, normalized_bearish)
                .clamp(0.0, 1.0);
        let disagreement_score = (1.0 - agreement_score).clamp(0.0, 1.0);
        let weighted_expected_return = candidates
            .iter()
            .map(|item| decimal_to_f64(&item.prediction.expected_return) * item.weight)
            .sum::<f64>()
            / total_weight;
        let weighted_confidence = candidates
            .iter()
            .map(|item| item.prediction.confidence_score * item.weight)
            .sum::<f64>()
            / total_weight;
        let weighted_uncertainty = candidates
            .iter()
            .map(|item| item.prediction.uncertainty_entropy * item.weight)
            .sum::<f64>()
            / total_weight;
        let interval_center_low = candidates
            .iter()
            .map(|item| decimal_to_f64(&item.prediction.interval.lower_bound) * item.weight)
            .sum::<f64>()
            / total_weight;
        let interval_center_high = candidates
            .iter()
            .map(|item| decimal_to_f64(&item.prediction.interval.upper_bound) * item.weight)
            .sum::<f64>()
            / total_weight;

        let confidence =
            (weighted_confidence * (1.0 - disagreement_score * 0.28)).clamp(0.05, 0.99);
        let uncertainty = (weighted_uncertainty + disagreement_score * 0.22).clamp(0.02, 0.98);
        // Shrunk toward zero when the members disagree: a forecast the
        // ensemble is arguing with itself about should not be stated as
        // confidently as one they all agree on. The constant is shared with
        // `attribution` so the explanation and the number cannot drift apart.
        let expected_return = (weighted_expected_return
            * (1.0 - disagreement_score * DISAGREEMENT_RETURN_DAMPING))
            .clamp(-0.25, 0.25);
        // Disagreement widens the band, and so does volatility — but the
        // volatility term is taken from the GARCH fit when there is one, so
        // the ensemble's own band is measured rather than scaled from the
        // regime detector's realized figure. Realized volatility looks back;
        // conditional volatility is a statement about the bars ahead, which
        // is what an interval around a forecast should be built from.
        let measured_volatility =
            StatisticalPredictor::horizon_volatility(&input.candles, horizon_in_bars(&input));
        let volatility_term = match measured_volatility {
            // Half the 90% half-width: the members' own intervals already
            // carry most of the band, and this is the correction on top.
            Some(volatility) => (volatility * 1.645 * 0.5).clamp(0.0, 0.20),
            None => input.regime.volatility_score * 0.10,
        };
        let interval_widening = disagreement_score * 0.015 + volatility_term;

        let dominant_signal = signal_from_probabilities(
            normalized_bullish,
            normalized_neutral,
            normalized_bearish,
            confidence,
            expected_return,
        );
        let ensemble_prediction = AiPrediction {
            id: Uuid::new_v4(),
            instrument: input.instrument.clone(),
            generated_at: Utc::now(),
            horizon_minutes: input.horizon_minutes,
            signal: dominant_signal,
            probabilities: DirectionalProbabilities {
                bullish: normalized_bullish,
                neutral: normalized_neutral,
                bearish: normalized_bearish,
            },
            expected_return: decimal_from_f64(expected_return),
            confidence_score: confidence,
            uncertainty_entropy: uncertainty,
            interval: PredictionInterval {
                lower_bound: decimal_from_f64(interval_center_low - interval_widening),
                upper_bound: decimal_from_f64(interval_center_high + interval_widening),
                confidence_level: 0.95,
            },
            model_version: "ensemble-v1".to_string(),
            is_tradeable: confidence >= 0.52
                && disagreement_score <= 0.55
                && matches!(
                    dominant_signal,
                    SignalDirection::StrongBuy
                        | SignalDirection::Buy
                        | SignalDirection::StrongSell
                        | SignalDirection::Sell
                ),
        };

        PredictionComparison {
            primary_model: PredictionModelKey::Ensemble.to_string(),
            ensemble_prediction,
            consensus: EnsembleConsensus {
                dominant_signal,
                agreement_score,
                disagreement_score,
                bullish_probability: normalized_bullish,
                neutral_probability: normalized_neutral,
                bearish_probability: normalized_bearish,
                active_models: candidates.len(),
            },
            candidates,
        }
    }

    pub fn predict_for_model(
        input: PredictionInput,
        model_key: PredictionModelKey,
    ) -> AiPrediction {
        let comparison = Self::compare(input);
        prediction_for_model_from_comparison(&comparison, model_key)
    }
}

pub fn prediction_for_model_from_comparison(
    comparison: &PredictionComparison,
    model_key: PredictionModelKey,
) -> AiPrediction {
    match model_key {
        PredictionModelKey::Ensemble => comparison.ensemble_prediction.clone(),
        _ => comparison
            .candidates
            .iter()
            .find(|candidate| candidate.model_key == model_key.to_string())
            .map(|candidate| candidate.prediction.clone())
            .unwrap_or_else(|| comparison.ensemble_prediction.clone()),
    }
}

fn build_prediction(
    instrument: &InstrumentId,
    horizon_minutes: u32,
    model_version: &str,
    expected_return: f64,
    confidence: f64,
    uncertainty: f64,
    confidence_level: f64,
) -> AiPrediction {
    let signal = signal_from_expected_return(confidence, expected_return);
    let directional_strength = expected_return.abs().min(0.08) * 7.0;
    let bullish = (0.30 + expected_return.max(0.0) * 7.4).clamp(0.05, 0.92);
    let bearish = (0.30 + (-expected_return).max(0.0) * 7.4).clamp(0.05, 0.92);
    let neutral =
        (1.0 - bullish - bearish + (0.10 - directional_strength).max(0.0)).clamp(0.0, 0.90);
    let probability_total = (bullish + bearish + neutral).max(1e-6);
    let interval_width = (0.008 + uncertainty * 0.04 + expected_return.abs() * 0.15).max(0.004);

    AiPrediction {
        id: Uuid::new_v4(),
        instrument: instrument.clone(),
        generated_at: Utc::now(),
        horizon_minutes,
        signal,
        probabilities: DirectionalProbabilities {
            bullish: bullish / probability_total,
            neutral: neutral / probability_total,
            bearish: bearish / probability_total,
        },
        expected_return: decimal_from_f64(expected_return),
        confidence_score: confidence,
        uncertainty_entropy: uncertainty,
        interval: PredictionInterval {
            lower_bound: decimal_from_f64(expected_return - interval_width),
            upper_bound: decimal_from_f64(expected_return + interval_width),
            confidence_level,
        },
        model_version: model_version.to_string(),
        is_tradeable: confidence >= 0.5
            && matches!(
                signal,
                SignalDirection::StrongBuy
                    | SignalDirection::Buy
                    | SignalDirection::StrongSell
                    | SignalDirection::Sell
            ),
    }
}

fn model_weight(model_key: &str, regime: RegimeLabel) -> f64 {
    match (model_key, regime) {
        ("momentum-v1", RegimeLabel::Bull | RegimeLabel::Bear) => 0.34,
        ("mean-reversion-v1", RegimeLabel::Range) => 0.34,
        ("regime-aware-v1", RegimeLabel::HighVolatility | RegimeLabel::Panic) => 0.34,
        // The statistical model's mean is deliberately near zero, so it is
        // weighted for what it contributes rather than what it claims: enough
        // to pull an over-excited ensemble toward the middle, and more of
        // that in a volatile market, where a damped forecast is the more
        // useful correction.
        ("statistical-v1", RegimeLabel::HighVolatility | RegimeLabel::Panic) => 0.26,
        ("statistical-v1", _) => 0.16,
        ("baseline-v2", _) => 0.32,
        ("momentum-v1", _) => 0.24,
        ("mean-reversion-v1", _) => 0.20,
        ("regime-aware-v1", _) => 0.24,
        _ => 0.20,
    }
}

fn signal_from_expected_return(confidence: f64, expected_return: f64) -> SignalDirection {
    if confidence < 0.42 {
        SignalDirection::NoTrade
    } else if expected_return > 0.020 {
        SignalDirection::StrongBuy
    } else if expected_return > 0.004 {
        SignalDirection::Buy
    } else if expected_return < -0.020 {
        SignalDirection::StrongSell
    } else if expected_return < -0.004 {
        SignalDirection::Sell
    } else {
        SignalDirection::Neutral
    }
}

fn signal_from_probabilities(
    bullish: f64,
    neutral: f64,
    bearish: f64,
    confidence: f64,
    expected_return: f64,
) -> SignalDirection {
    if confidence < 0.40 {
        return SignalDirection::NoTrade;
    }

    if bullish >= bearish && bullish >= neutral {
        if expected_return > 0.020 {
            SignalDirection::StrongBuy
        } else if expected_return > 0.003 {
            SignalDirection::Buy
        } else {
            SignalDirection::Neutral
        }
    } else if bearish >= bullish && bearish >= neutral {
        if expected_return < -0.020 {
            SignalDirection::StrongSell
        } else if expected_return < -0.003 {
            SignalDirection::Sell
        } else {
            SignalDirection::Neutral
        }
    } else {
        SignalDirection::Neutral
    }
}

fn dominant_probability(bullish: f64, neutral: f64, bearish: f64) -> f64 {
    bullish.max(neutral).max(bearish)
}

fn decimal_from_f64(value: f64) -> Decimal {
    Decimal::from_str_exact(&format!("{value:.8}")).unwrap_or(Decimal::ZERO)
}

fn decimal_to_f64(value: &Decimal) -> f64 {
    value.to_string().parse::<f64>().unwrap_or(0.0)
}

fn trailing_average(values: &[f64], lookback: usize) -> f64 {
    if values.is_empty() {
        return 0.0;
    }

    let count = lookback.min(values.len()).max(1);
    let start = values.len().saturating_sub(count);
    values[start..].iter().sum::<f64>() / count as f64
}

fn pct_distance(current: f64, average: f64) -> f64 {
    if average.abs() < f64::EPSILON {
        0.0
    } else {
        (current - average) / average
    }
}

fn window_return(closes: &[f64], lookback: usize) -> f64 {
    if closes.len() < 2 {
        return 0.0;
    }

    let effective_lookback = lookback.min(closes.len() - 1);
    let current = closes.last().copied().unwrap_or(0.0);
    let base_index = closes.len().saturating_sub(1 + effective_lookback);
    let base = closes.get(base_index).copied().unwrap_or(current);
    if base.abs() < f64::EPSILON {
        0.0
    } else {
        (current - base) / base
    }
}

fn recent_vs_prior_average(values: &[f64], recent_window: usize, prior_window: usize) -> f64 {
    if values.is_empty() {
        return 1.0;
    }

    let recent_count = recent_window.min(values.len()).max(1);
    let recent_start = values.len() - recent_count;
    let recent_avg = values[recent_start..].iter().sum::<f64>() / recent_count as f64;

    let prior_end = recent_start;
    let prior_count = prior_window.min(prior_end).max(1);
    let prior_start = prior_end.saturating_sub(prior_count);
    let prior_avg = if prior_end > prior_start {
        values[prior_start..prior_end].iter().sum::<f64>() / (prior_end - prior_start) as f64
    } else {
        recent_avg.max(1.0)
    };

    if prior_avg.abs() < f64::EPSILON {
        1.0
    } else {
        (recent_avg / prior_avg).clamp(0.5, 1.8)
    }
}

fn aligned_signals(values: &[f64]) -> f64 {
    let non_zero = values
        .iter()
        .copied()
        .filter(|value| value.abs() > f64::EPSILON)
        .collect::<Vec<_>>();
    if non_zero.is_empty() {
        return 0.0;
    }

    let positive = non_zero.iter().filter(|value| **value > 0.0).count() as f64;
    let negative = non_zero.iter().filter(|value| **value < 0.0).count() as f64;
    ((positive.max(negative) / non_zero.len() as f64) - 0.5).max(0.0) * 2.0
}

pub fn prediction_subsystem_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use aureon_core::{AssetClass, Candle, InstrumentId};
    use aureon_regime::{RegimeAssessment, RegimeLabel};
    use chrono::{Duration, Utc};
    use rust_decimal::Decimal;

    use super::{BaselinePredictor, MultiModelPredictor, PredictionInput, PredictionModelKey};

    fn sample_input() -> PredictionInput {
        let now = Utc::now();
        let candles = (0..24)
            .map(|index| Candle {
                timestamp: now + Duration::minutes(index),
                open: Decimal::new(100 + index, 0),
                high: Decimal::new(101 + index, 0),
                low: Decimal::new(99 + index, 0),
                close: Decimal::new(100 + index * 2, 0),
                volume: Decimal::new(1_000 + index * 10, 0),
            })
            .collect::<Vec<_>>();

        PredictionInput {
            instrument: InstrumentId::new("BTCUSD", AssetClass::Crypto),
            candles,
            horizon_minutes: 60,
            regime: RegimeAssessment {
                label: RegimeLabel::Bull,
                trend_score: 0.03,
                volatility_score: 0.01,
                confidence: 0.8,
            },
        }
    }

    #[test]
    fn produces_tradeable_prediction_for_positive_series() {
        let prediction = BaselinePredictor::predict(sample_input());
        assert!(prediction.confidence_score > 0.4);
    }

    #[test]
    fn compares_multiple_models_and_builds_ensemble() {
        let comparison = MultiModelPredictor::compare(sample_input());
        // Every non-ensemble key has to appear as a candidate. Asserting a
        // literal count means adding a model breaks the test for no reason,
        // and forgetting to wire one in does not.
        let expected = PredictionModelKey::all().len() - 1;
        assert_eq!(comparison.candidates.len(), expected);
        assert_eq!(comparison.primary_model, "ensemble-v1");
        assert!(comparison.consensus.active_models >= expected);

        for key in PredictionModelKey::all() {
            if key == PredictionModelKey::Ensemble {
                continue;
            }
            assert!(
                comparison
                    .candidates
                    .iter()
                    .any(|candidate| candidate.model_key == key.as_str()),
                "{key:?} is a model the API offers but the ensemble never runs"
            );
        }
    }

    #[test]
    fn every_candidate_carries_a_positive_weight() {
        // A model with zero weight is invisible in the consensus while still
        // being listed as a member, which reads as agreement it never gave.
        let comparison = MultiModelPredictor::compare(sample_input());
        for candidate in &comparison.candidates {
            assert!(
                candidate.weight > 0.0,
                "{} has no weight",
                candidate.model_key
            );
        }
    }

    #[test]
    fn the_statistical_model_is_reachable_by_the_names_a_client_sends() {
        for name in ["statistical", "statistical-v1", "arima", "garch"] {
            assert_eq!(
                name.parse::<PredictionModelKey>(),
                Ok(PredictionModelKey::Statistical)
            );
        }
    }
}
