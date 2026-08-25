//! Folding news and social sentiment into a price prediction.
//!
//! News is a *modifier*, never a driver. The price models produce the
//! prediction; this step nudges it and widens or narrows the confidence based
//! on how much corroborating coverage exists. The cap is deliberately small —
//! sentiment scoring is noisy, and a headline should never be able to flip a
//! signal on its own.
//!
//! The crate takes plain numbers rather than depending on `aureon-news`, so
//! the sentiment source stays swappable (lexicon today, an LLM extractor
//! later) without touching the prediction layer.

use aureon_core::{decimal_to_f64, AiPrediction, DirectionalProbabilities};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// The most a news signal can move the expected return, in absolute terms.
/// At 1.5% it can sharpen or soften a call but cannot manufacture one.
const MAX_RETURN_ADJUSTMENT: f64 = 0.015;

/// Structured sentiment context for one instrument.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct NewsContext {
    /// Blended sentiment in `[-1, 1]`.
    pub bias: f64,
    /// How trustworthy the bias is, in `[0, 1]`.
    pub confidence: f64,
    /// How much coverage the instrument is getting, in `[0, 1]`.
    pub attention: f64,
}

impl NewsContext {
    pub fn neutral() -> Self {
        Self::default()
    }

    /// Effective strength of the signal. Coverage without confidence, or
    /// confidence without coverage, both come out weak.
    pub fn strength(&self) -> f64 {
        (self.confidence.clamp(0.0, 1.0) * self.attention.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }

    pub fn is_meaningful(&self) -> bool {
        self.strength() > 0.05 && self.bias.abs() > 0.05
    }
}

/// What the news step changed, kept alongside the prediction so the UI can
/// show the before and after rather than an unexplained number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsAdjustment {
    pub applied: bool,
    pub base_expected_return: f64,
    pub adjusted_expected_return: f64,
    pub return_delta: f64,
    pub base_confidence: f64,
    pub adjusted_confidence: f64,
    pub context: NewsContext,
    pub rationale: String,
}

/// Apply `context` to `prediction`, returning the adjusted prediction and a
/// record of what changed.
pub fn apply_news_context(
    prediction: &AiPrediction,
    context: NewsContext,
) -> (AiPrediction, NewsAdjustment) {
    let base_return = decimal_to_f64(&prediction.expected_return);
    let base_confidence = prediction.confidence_score;

    if !context.is_meaningful() {
        return (
            prediction.clone(),
            NewsAdjustment {
                applied: false,
                base_expected_return: base_return,
                adjusted_expected_return: base_return,
                return_delta: 0.0,
                base_confidence,
                adjusted_confidence: base_confidence,
                context,
                rationale: "no meaningful news coverage for this asset".to_string(),
            },
        );
    }

    let strength = context.strength();
    let delta = (context.bias.clamp(-1.0, 1.0) * strength * MAX_RETURN_ADJUSTMENT)
        .clamp(-MAX_RETURN_ADJUSTMENT, MAX_RETURN_ADJUSTMENT);
    let adjusted_return = (base_return + delta).clamp(-0.25, 0.25);

    // News agreeing with the price model is corroboration and raises
    // confidence; news contradicting it is a warning and lowers confidence.
    let agrees = base_return.signum() == context.bias.signum() && base_return.abs() > 1e-6;
    let confidence_shift = if agrees {
        strength * 0.06
    } else {
        -strength * 0.10
    };
    let adjusted_confidence = (base_confidence + confidence_shift).clamp(0.05, 0.99);

    let rationale = if agrees {
        format!(
            "News sentiment ({:+.2}) agrees with the price model; confidence raised to {:.0}%.",
            context.bias,
            adjusted_confidence * 100.0
        )
    } else {
        format!(
            "News sentiment ({:+.2}) contradicts the price model; confidence cut to {:.0}%.",
            context.bias,
            adjusted_confidence * 100.0
        )
    };

    let mut adjusted = prediction.clone();
    adjusted.expected_return = decimal_from_f64(adjusted_return);
    adjusted.confidence_score = adjusted_confidence;
    adjusted.probabilities = shift_probabilities(&prediction.probabilities, delta);

    (
        adjusted,
        NewsAdjustment {
            applied: true,
            base_expected_return: base_return,
            adjusted_expected_return: adjusted_return,
            return_delta: delta,
            base_confidence,
            adjusted_confidence,
            context,
            rationale,
        },
    )
}

/// Move probability mass between bullish and bearish in proportion to the
/// return adjustment, keeping the three probabilities summed to 1.
fn shift_probabilities(
    probabilities: &DirectionalProbabilities,
    delta: f64,
) -> DirectionalProbabilities {
    let shift = (delta / MAX_RETURN_ADJUSTMENT * 0.06).clamp(-0.06, 0.06);
    let bullish = (probabilities.bullish + shift).clamp(0.01, 0.98);
    let bearish = (probabilities.bearish - shift).clamp(0.01, 0.98);
    let neutral = probabilities.neutral.clamp(0.01, 0.98);
    let total = (bullish + bearish + neutral).max(1e-6);

    DirectionalProbabilities {
        bullish: bullish / total,
        neutral: neutral / total,
        bearish: bearish / total,
    }
}

fn decimal_from_f64(value: f64) -> Decimal {
    Decimal::from_str_exact(&format!("{value:.8}")).unwrap_or(Decimal::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aureon_core::{AssetClass, InstrumentId, PredictionInterval, SignalDirection};
    use chrono::Utc;
    use uuid::Uuid;

    fn prediction(expected_return: f64) -> AiPrediction {
        AiPrediction {
            id: Uuid::new_v4(),
            instrument: InstrumentId::new("AAPL", AssetClass::Stock),
            generated_at: Utc::now(),
            horizon_minutes: 60,
            signal: SignalDirection::Buy,
            probabilities: DirectionalProbabilities {
                bullish: 0.5,
                neutral: 0.3,
                bearish: 0.2,
            },
            expected_return: decimal_from_f64(expected_return),
            confidence_score: 0.6,
            uncertainty_entropy: 0.3,
            interval: PredictionInterval {
                lower_bound: Decimal::ZERO,
                upper_bound: Decimal::ZERO,
                confidence_level: 0.95,
            },
            model_version: "baseline-v2".to_string(),
            is_tradeable: true,
        }
    }

    fn strong_context(bias: f64) -> NewsContext {
        NewsContext {
            bias,
            confidence: 0.9,
            attention: 0.9,
        }
    }

    #[test]
    fn neutral_context_changes_nothing() {
        let base = prediction(0.02);
        let (adjusted, record) = apply_news_context(&base, NewsContext::neutral());

        assert!(!record.applied);
        assert_eq!(adjusted.expected_return, base.expected_return);
        assert_eq!(adjusted.confidence_score, base.confidence_score);
    }

    #[test]
    fn positive_news_lifts_a_bullish_call() {
        let base = prediction(0.02);
        let (adjusted, record) = apply_news_context(&base, strong_context(0.8));

        assert!(record.applied);
        assert!(record.adjusted_expected_return > record.base_expected_return);
        assert!(adjusted.confidence_score > base.confidence_score);
    }

    #[test]
    fn contradicting_news_cuts_confidence() {
        let base = prediction(0.02);
        let (adjusted, record) = apply_news_context(&base, strong_context(-0.8));

        assert!(record.adjusted_expected_return < record.base_expected_return);
        assert!(
            adjusted.confidence_score < base.confidence_score,
            "confidence should fall when news disagrees"
        );
    }

    #[test]
    fn adjustment_is_capped() {
        let base = prediction(0.02);
        let (_, record) = apply_news_context(
            &base,
            NewsContext {
                bias: 1.0,
                confidence: 1.0,
                attention: 1.0,
            },
        );

        assert!(record.return_delta.abs() <= MAX_RETURN_ADJUSTMENT + 1e-9);
    }

    #[test]
    fn weak_coverage_is_ignored() {
        let base = prediction(0.02);
        let (_, record) = apply_news_context(
            &base,
            NewsContext {
                bias: 0.9,
                confidence: 0.9,
                attention: 0.01,
            },
        );

        assert!(
            !record.applied,
            "one obscure post should not move a forecast"
        );
    }

    #[test]
    fn probabilities_stay_normalized() {
        let base = prediction(0.02);
        let (adjusted, _) = apply_news_context(&base, strong_context(0.9));
        let total = adjusted.probabilities.bullish
            + adjusted.probabilities.neutral
            + adjusted.probabilities.bearish;

        assert!(
            (total - 1.0).abs() < 1e-9,
            "probabilities summed to {total}"
        );
        assert!(adjusted.probabilities.bullish > base.probabilities.bullish);
    }
}
