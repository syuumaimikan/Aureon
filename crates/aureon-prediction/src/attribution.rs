//! Why the forecast says what it says.
//!
//! # Every factor here is a real input
//!
//! Aureon's standing rule is that an explanation may never state a reason
//! that does not exist. So this does not describe the forecast in words a
//! language model thought sounded plausible — it decomposes the number that
//! was actually produced into the contributions that actually produced it.
//!
//! Each ensemble member's contribution is its weight times how far its own
//! expected return sits from the ensemble's. The news adjustment is the
//! figure the news layer already applied. Nothing is added that was not part
//! of the arithmetic.
//!
//! The consequence is that the factors sum to the forecast, and
//! [`Attribution::residual`] reports whatever does not — a residual that is
//! not near zero means something moved the number that this cannot see, and
//! it is shown rather than hidden.

use serde::{Deserialize, Serialize};

use crate::{ModelPredictionCandidate, PredictionComparison, DISAGREEMENT_RETURN_DAMPING};

/// What kind of thing moved the forecast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactorKind {
    /// One member of the ensemble.
    Model,
    /// The news layer's adjustment.
    News,
    /// The ensemble pulling its own forecast toward zero because its members
    /// disagree. A real step in the arithmetic, not a narrative flourish.
    Consensus,
}

/// One contribution to the expected return.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Factor {
    pub kind: FactorKind,
    /// The model key, or `news`.
    pub key: String,
    pub label: String,
    /// How much of the expected return this accounts for, as a fraction.
    /// Signed: negative means it pulled the forecast down.
    pub contribution: f64,
    /// The weight this factor carried, for the ones that have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
}

/// The forecast, broken into what produced it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attribution {
    /// The number being explained.
    pub expected_return: f64,
    /// The weighted mean of the ensemble before anything adjusted it.
    pub ensemble_base: f64,
    pub factors: Vec<Factor>,
    /// How much of `expected_return` the factors do not account for.
    ///
    /// Reported rather than absorbed into the largest factor. A residual
    /// that is not near zero means something moved the forecast that this
    /// decomposition cannot see, and quietly folding it in would present a
    /// gap in the explanation as part of the explanation.
    pub residual: f64,
    /// How much the members disagreed, from the ensemble's own consensus.
    /// High disagreement with a confident headline is worth seeing.
    pub disagreement: f64,
}

impl Attribution {
    /// Whether the factors account for the forecast.
    ///
    /// A client should say so when they do not, rather than drawing a bar
    /// chart that appears complete.
    pub fn is_complete(&self) -> bool {
        self.residual.abs() < 1e-6
    }

    /// Factors ordered by how much they moved the number, largest first.
    ///
    /// By absolute size, so the biggest drag ranks alongside the biggest
    /// push. A list sorted by signed value would bury the strongest negative
    /// at the bottom, which is the one a reader most needs to see.
    pub fn ranked(&self) -> Vec<&Factor> {
        let mut ordered: Vec<&Factor> = self.factors.iter().collect();
        ordered.sort_by(|left, right| {
            right
                .contribution
                .abs()
                .partial_cmp(&left.contribution.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        ordered
    }
}

/// Decompose an ensemble forecast.
///
/// `news_adjustment` is the return the news layer added, already applied to
/// `expected_return`. Pass `0.0` when news did not move it.
pub fn attribute(
    comparison: &PredictionComparison,
    expected_return: f64,
    news_adjustment: f64,
) -> Attribution {
    let candidates: &[ModelPredictionCandidate] = &comparison.candidates;

    // The ensemble's own weighted mean, which is what the members produced
    // before news touched it.
    let total_weight: f64 = candidates.iter().map(|entry| entry.weight).sum();
    let ensemble_base: f64 = if total_weight > 0.0 {
        candidates
            .iter()
            .map(|entry| {
                entry.weight * aureon_core::decimal_to_f64(&entry.prediction.expected_return)
            })
            .sum::<f64>()
            / total_weight
    } else {
        0.0
    };

    let mut factors: Vec<Factor> = candidates
        .iter()
        .filter(|entry| entry.weight > 0.0)
        .map(|entry| {
            let share = entry.weight / total_weight.max(f64::EPSILON);
            Factor {
                kind: FactorKind::Model,
                key: entry.model_key.clone(),
                label: entry.display_name.clone(),
                // Its share of the weighted mean. These sum to
                // `ensemble_base` by construction, which is what makes the
                // residual meaningful.
                contribution: share
                    * aureon_core::decimal_to_f64(&entry.prediction.expected_return),
                weight: Some(share),
            }
        })
        .collect();

    // The ensemble shrinks its weighted mean when its members disagree.
    // Computed from the same constant the ensemble uses rather than inferred
    // from the gap: inferring it would relabel whatever is unexplained as
    // this, which is exactly the dishonesty the residual exists to prevent.
    let shrink =
        -ensemble_base * comparison.consensus.disagreement_score * DISAGREEMENT_RETURN_DAMPING;
    if shrink != 0.0 {
        factors.push(Factor {
            kind: FactorKind::Consensus,
            key: "consensus".to_string(),
            label: "Model disagreement".to_string(),
            contribution: shrink,
            weight: None,
        });
    }

    if news_adjustment != 0.0 {
        factors.push(Factor {
            kind: FactorKind::News,
            key: "news".to_string(),
            label: "News".to_string(),
            contribution: news_adjustment,
            weight: None,
        });
    }

    let accounted: f64 = factors.iter().map(|factor| factor.contribution).sum();

    Attribution {
        expected_return,
        ensemble_base,
        factors,
        residual: expected_return - accounted,
        disagreement: comparison.consensus.disagreement_score,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EnsembleConsensus, ModelPredictionCandidate};
    use aureon_core::{
        AiPrediction, AssetClass, DirectionalProbabilities, InstrumentId, PredictionInterval,
        SignalDirection,
    };
    use rust_decimal::Decimal;

    fn prediction(expected: f64) -> AiPrediction {
        AiPrediction {
            id: uuid::Uuid::new_v4(),
            instrument: InstrumentId::new("AAPL", AssetClass::Stock),
            generated_at: chrono::Utc::now(),
            horizon_minutes: 60,
            signal: SignalDirection::Buy,
            probabilities: DirectionalProbabilities {
                bullish: 0.6,
                neutral: 0.2,
                bearish: 0.2,
            },
            expected_return: Decimal::from_f64_retain(expected).unwrap(),
            confidence_score: 0.7,
            uncertainty_entropy: 0.5,
            interval: PredictionInterval {
                lower_bound: Decimal::from_f64_retain(90.0).unwrap(),
                upper_bound: Decimal::from_f64_retain(110.0).unwrap(),
                confidence_level: 0.95,
            },
            model_version: "test".to_string(),
            is_tradeable: true,
        }
    }

    fn candidate(key: &str, weight: f64, expected: f64) -> ModelPredictionCandidate {
        ModelPredictionCandidate {
            model_key: key.to_string(),
            display_name: key.to_string(),
            weight,
            // No measured record in these fixtures: attribution explains the
            // weights it is handed, and where they came from is not its
            // subject.
            prior_weight: weight,
            skill: None,
            prediction: prediction(expected),
        }
    }

    /// Members in full agreement, so the shrink is zero and the other tests
    /// are about one thing each.
    fn comparison(candidates: Vec<ModelPredictionCandidate>) -> PredictionComparison {
        disputed(candidates, 0.0)
    }

    fn disputed(
        candidates: Vec<ModelPredictionCandidate>,
        disagreement: f64,
    ) -> PredictionComparison {
        PredictionComparison {
            primary_model: "ensemble".to_string(),
            ensemble_prediction: prediction(0.02),
            consensus: EnsembleConsensus {
                dominant_signal: SignalDirection::Buy,
                agreement_score: 1.0 - disagreement,
                disagreement_score: disagreement,
                bullish_probability: 0.6,
                neutral_probability: 0.2,
                bearish_probability: 0.2,
                active_models: candidates.len(),
            },
            candidates,
        }
    }

    #[test]
    fn the_factors_account_for_the_forecast() {
        // The property the whole module rests on: if they do not sum to the
        // number being explained, the explanation is not of that number.
        let comparison = comparison(vec![candidate("a", 0.5, 0.04), candidate("b", 0.5, 0.00)]);
        // Weighted mean is 0.02, plus a 0.005 news nudge.
        let attribution = attribute(&comparison, 0.025, 0.005);

        assert!(
            attribution.is_complete(),
            "residual {}",
            attribution.residual
        );
        assert!((attribution.ensemble_base - 0.02).abs() < 1e-9);
    }

    #[test]
    fn a_gap_in_the_explanation_is_reported_rather_than_hidden() {
        // Something moved the forecast that this cannot see. Folding it into
        // the largest factor would present a gap as part of the explanation.
        let comparison = comparison(vec![candidate("a", 1.0, 0.02)]);
        let attribution = attribute(&comparison, 0.05, 0.0);

        assert!(!attribution.is_complete());
        assert!((attribution.residual - 0.03).abs() < 1e-9);
    }

    #[test]
    fn a_model_that_pulled_the_forecast_down_shows_a_negative_contribution() {
        // Not an absolute magnitude. Which way a factor pushed is the
        // information.
        let comparison = comparison(vec![
            candidate("bull", 0.5, 0.06),
            candidate("bear", 0.5, -0.02),
        ]);
        let attribution = attribute(&comparison, 0.02, 0.0);

        let bear = attribution
            .factors
            .iter()
            .find(|factor| factor.key == "bear")
            .unwrap();
        assert!(bear.contribution < 0.0, "{}", bear.contribution);
    }

    #[test]
    fn the_biggest_drag_ranks_alongside_the_biggest_push() {
        // Sorted by signed value, the strongest negative sinks to the bottom
        // — and it is the one a reader most needs to see.
        let comparison = comparison(vec![
            candidate("small", 0.34, 0.01),
            candidate("bear", 0.33, -0.09),
            candidate("bull", 0.33, 0.04),
        ]);
        let attribution = attribute(&comparison, 0.0, 0.0);

        assert_eq!(attribution.ranked()[0].key, "bear");
    }

    #[test]
    fn news_appears_as_its_own_factor_with_the_figure_that_was_applied() {
        let comparison = comparison(vec![candidate("a", 1.0, 0.02)]);
        let attribution = attribute(&comparison, 0.035, 0.015);

        let news = attribution
            .factors
            .iter()
            .find(|factor| factor.kind == FactorKind::News)
            .expect("a news factor");
        assert!((news.contribution - 0.015).abs() < 1e-9);
        assert!(news.weight.is_none());
    }

    #[test]
    fn news_that_moved_nothing_is_not_listed_as_a_reason() {
        // A zero-contribution factor on a chart implies news was considered
        // and found neutral, which is a different claim from news not having
        // been applied at all.
        let comparison = comparison(vec![candidate("a", 1.0, 0.02)]);
        let attribution = attribute(&comparison, 0.02, 0.0);

        assert!(attribution
            .factors
            .iter()
            .all(|factor| factor.kind != FactorKind::News));
    }

    #[test]
    fn a_model_carrying_no_weight_is_not_listed() {
        // It contributed nothing, and listing it would suggest it was part
        // of the answer.
        let comparison = comparison(vec![
            candidate("used", 1.0, 0.02),
            candidate("ignored", 0.0, 0.50),
        ]);
        let attribution = attribute(&comparison, 0.02, 0.0);

        assert_eq!(attribution.factors.len(), 1);
        assert_eq!(attribution.factors[0].key, "used");
    }

    #[test]
    fn weights_are_reported_as_shares_that_sum_to_one() {
        // So a client can render "Transformer 32%" without renormalising and
        // possibly disagreeing with the contributions.
        let comparison = comparison(vec![candidate("a", 3.0, 0.02), candidate("b", 1.0, 0.02)]);
        let attribution = attribute(&comparison, 0.02, 0.0);

        let total: f64 = attribution
            .factors
            .iter()
            .filter_map(|factor| factor.weight)
            .sum();
        assert!((total - 1.0).abs() < 1e-9, "shares summed to {total}");

        let first = &attribution.factors[0];
        assert!((first.weight.unwrap() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn an_ensemble_with_no_weight_at_all_does_not_divide_by_zero() {
        let comparison = comparison(vec![candidate("a", 0.0, 0.02)]);
        let attribution = attribute(&comparison, 0.0, 0.0);

        assert!(attribution.ensemble_base.is_finite());
        assert!(attribution.residual.is_finite());
        assert!(attribution.factors.is_empty());
    }

    #[test]
    fn disagreement_is_carried_through_from_the_ensemble() {
        // High disagreement behind a confident headline is worth seeing.
        let comparison = disputed(vec![candidate("a", 1.0, 0.02)], 0.2);
        let attribution = attribute(&comparison, 0.02, 0.0);
        assert!((attribution.disagreement - 0.2).abs() < 1e-9);
    }

    #[test]
    fn the_shrink_from_disagreement_is_named_rather_than_left_as_a_residual() {
        // Found on live data: the ensemble pulls its weighted mean toward
        // zero when its members argue, and the attribution did not know. The
        // residual surfaced it, which is what the residual is for -- and the
        // fix is to name the factor, not to widen the tolerance.
        let base = 0.0151;
        let disagreement = 0.566;
        let comparison = disputed(vec![candidate("a", 1.0, base)], disagreement);

        // What the ensemble itself would produce.
        let shrunk = base * (1.0 - disagreement * DISAGREEMENT_RETURN_DAMPING);
        let attribution = attribute(&comparison, shrunk, 0.0);

        let consensus = attribution
            .factors
            .iter()
            .find(|factor| factor.kind == FactorKind::Consensus)
            .expect("a consensus factor");
        assert!(consensus.contribution < 0.0, "{}", consensus.contribution);

        assert!(
            attribution.is_complete(),
            "residual was {}",
            attribution.residual
        );
    }

    #[test]
    fn models_in_agreement_produce_no_disagreement_factor() {
        // A zero-contribution bar would imply the ensemble argued and settled
        // on nothing, which is a different claim from it not having argued.
        let comparison = comparison(vec![candidate("a", 1.0, 0.02)]);
        let attribution = attribute(&comparison, 0.02, 0.0);

        assert!(attribution
            .factors
            .iter()
            .all(|factor| factor.kind != FactorKind::Consensus));
    }
}
