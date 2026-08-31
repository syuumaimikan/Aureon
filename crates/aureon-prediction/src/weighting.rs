//! Ensemble weights that respond to how the models have actually done.
//!
//! The regime prior in [`crate::model_weight`] encodes a belief: momentum
//! should matter more in a trend, mean reversion more in a range. That belief
//! is reasonable and it is also untested — it is the same on an instrument
//! where momentum has worked for two years and one where it has never worked.
//!
//! This module lets the record adjust the belief. It does not replace it.
//!
//! # Three things this is careful about
//!
//! **Shrinkage.** A hit rate over twenty forecasts is barely a measurement.
//! The adjustment is scaled by `n / (n + K)`, so a young track record moves
//! the weight hardly at all and a long one moves it most of the way. Without
//! this, the first model to get a lucky run would dominate the ensemble.
//!
//! **Bounds.** No amount of measured skill can zero a model out or let one
//! run away with the ensemble. A model at the floor still contributes, and
//! still appears in the candidate list with its weight visible — which is
//! what lets a reader see that it has been demoted, rather than watching it
//! silently vanish from a consensus it used to be part of.
//!
//! **Brier before accuracy.** Directional accuracy ignores confidence, so a
//! model that says "55% up" on everything can post a respectable hit rate
//! while carrying no information at all. Promoting it is exactly the failure
//! this is supposed to prevent, so the Brier score — which rewards being
//! right *and* being appropriately confident — is the primary basis, and
//! accuracy is only the fallback when there is no Brier score to use.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::scorecard::{Scorecard, MIN_SAMPLE};

/// How many resolved forecasts it takes for the measurement to carry half its
/// full influence.
///
/// At `n = K` the adjustment is applied at half strength; at `4K` at 80%.
/// Chosen so a model needs a few hundred resolved forecasts — months of daily
/// ones — before the record substantially overrides the prior, which is about
/// how long it takes for a hit rate on financial forecasts to mean anything.
pub const HALF_INFLUENCE_SAMPLES: f64 = 120.0;

/// The furthest a measured record may move a weight.
///
/// A model that has been consistently poor loses most but not all of its
/// voice; one that has been good gains, but cannot become the ensemble.
pub const MIN_MULTIPLIER: f64 = 0.45;
pub const MAX_MULTIPLIER: f64 = 1.75;

/// What a model's measured skill was derived from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillBasis {
    /// The Brier score — right, and appropriately confident.
    Brier,
    /// Directional accuracy alone, used when no Brier score is available.
    DirectionAccuracy,
    /// Nothing measured yet; the prior stands unadjusted.
    Prior,
}

/// One model's measured standing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSkill {
    pub model: String,
    /// What the prior weight is multiplied by.
    pub multiplier: f64,
    /// Resolved forecasts behind the figure.
    pub samples: usize,
    pub basis: SkillBasis,
}

impl ModelSkill {
    /// A model with no record: the prior stands.
    pub fn unmeasured(model: &str) -> Self {
        Self {
            model: model.to_string(),
            multiplier: 1.0,
            samples: 0,
            basis: SkillBasis::Prior,
        }
    }
}

/// Measured skill per model, keyed by model version.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkillTable {
    entries: HashMap<String, ModelSkill>,
}

impl SkillTable {
    /// Build a table from whatever scorecards are available.
    ///
    /// Scorecards below the reporting threshold contribute nothing, because
    /// they carry no rates to read — [`crate::scorecard::score`] withholds
    /// them deliberately, and inventing one here would defeat that.
    pub fn from_scorecards(cards: &[Scorecard]) -> Self {
        let entries = cards
            .iter()
            .map(|card| (card.model.clone(), skill_of(card)))
            .collect();
        Self { entries }
    }

    /// This model's standing, or the unmeasured default.
    pub fn get(&self, model: &str) -> ModelSkill {
        self.entries
            .get(model)
            .cloned()
            .unwrap_or_else(|| ModelSkill::unmeasured(model))
    }

    /// Apply a model's measured standing to its prior weight.
    pub fn adjust(&self, model: &str, prior: f64) -> f64 {
        (prior * self.get(model).multiplier).max(0.0)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Every measured entry, for display.
    pub fn entries(&self) -> Vec<ModelSkill> {
        let mut entries: Vec<ModelSkill> = self.entries.values().cloned().collect();
        entries.sort_by(|left, right| left.model.cmp(&right.model));
        entries
    }
}

/// Turn one scorecard into a weight multiplier.
fn skill_of(card: &Scorecard) -> ModelSkill {
    if card.resolved < MIN_SAMPLE {
        return ModelSkill {
            model: card.model.clone(),
            multiplier: 1.0,
            samples: card.resolved,
            basis: SkillBasis::Prior,
        };
    }

    // `raw` is centred on zero: positive is better than the reference, and
    // the reference in both cases is what a model with no information gets.
    let (raw, basis) = match (card.brier_score, card.direction_accuracy) {
        // A Brier score of 0.25 is what predicting 50/50 every time earns.
        // Below that is informative; above it is worse than saying nothing.
        // Scaled by 4 so the full usable range maps to roughly -1..1.
        (Some(brier), _) => ((0.25 - brier) * 4.0, SkillBasis::Brier),
        // A coin flip is 0.5. Scaled by 4 as well, so 62.5% accuracy carries
        // the same weight as the equivalent Brier improvement — the two bases
        // must not disagree about what "good" is worth.
        (None, Some(accuracy)) => ((accuracy - 0.5) * 4.0, SkillBasis::DirectionAccuracy),
        (None, None) => {
            return ModelSkill {
                model: card.model.clone(),
                multiplier: 1.0,
                samples: card.resolved,
                basis: SkillBasis::Prior,
            }
        }
    };

    let confidence_in_measurement =
        card.resolved as f64 / (card.resolved as f64 + HALF_INFLUENCE_SAMPLES);
    let multiplier = (1.0 + raw * confidence_in_measurement).clamp(MIN_MULTIPLIER, MAX_MULTIPLIER);

    ModelSkill {
        model: card.model.clone(),
        multiplier,
        samples: card.resolved,
        basis,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        skill_of, SkillBasis, SkillTable, HALF_INFLUENCE_SAMPLES, MAX_MULTIPLIER, MIN_MULTIPLIER,
    };
    use crate::scorecard::{Scorecard, MIN_SAMPLE};

    fn card(model: &str, resolved: usize, brier: Option<f64>, accuracy: Option<f64>) -> Scorecard {
        Scorecard {
            model: model.to_string(),
            resolved,
            pending: 0,
            direction_accuracy: accuracy,
            brier_score: brier,
            interval_coverage: Some(0.9),
            mean_absolute_error: Some(0.01),
            calibration: Vec::new(),
            calibration_error: None,
        }
    }

    #[test]
    fn a_model_with_no_record_keeps_its_prior_exactly() {
        let table = SkillTable::default();
        assert_eq!(table.adjust("momentum-v1", 0.34), 0.34);
        assert_eq!(table.get("momentum-v1").basis, SkillBasis::Prior);
    }

    #[test]
    fn a_scorecard_below_the_reporting_threshold_changes_nothing() {
        // `score` withholds rates below MIN_SAMPLE on purpose; deriving a
        // weight from one anyway would route around that decision.
        let skill = skill_of(&card("m", MIN_SAMPLE - 1, Some(0.05), Some(0.9)));
        assert_eq!(skill.multiplier, 1.0);
        assert_eq!(skill.basis, SkillBasis::Prior);
    }

    #[test]
    fn a_good_record_raises_the_weight_and_a_poor_one_lowers_it() {
        let good = skill_of(&card("good", 1_000, Some(0.15), None));
        let poor = skill_of(&card("poor", 1_000, Some(0.35), None));

        assert!(good.multiplier > 1.0, "{}", good.multiplier);
        assert!(poor.multiplier < 1.0, "{}", poor.multiplier);
        assert_eq!(good.basis, SkillBasis::Brier);
    }

    #[test]
    fn an_uninformative_brier_score_leaves_the_weight_alone() {
        // 0.25 is what predicting 50/50 on everything earns. It is neither
        // evidence for nor against the model.
        let skill = skill_of(&card("m", 1_000, Some(0.25), None));
        assert!(
            (skill.multiplier - 1.0).abs() < 1e-9,
            "{}",
            skill.multiplier
        );
    }

    #[test]
    fn a_short_record_moves_the_weight_far_less_than_a_long_one() {
        // The property that stops one lucky run from taking over: the same
        // measured skill over 20 forecasts must barely register.
        let brief = skill_of(&card("m", 20, Some(0.10), None));
        let long = skill_of(&card("m", 4_000, Some(0.10), None));

        assert!(brief.multiplier < long.multiplier);
        assert!(
            (brief.multiplier - 1.0).abs() < (long.multiplier - 1.0).abs() / 3.0,
            "brief {} vs long {}",
            brief.multiplier,
            long.multiplier
        );
    }

    #[test]
    fn the_half_influence_point_is_where_it_says_it_is() {
        // Documented behaviour, so it should be asserted rather than trusted.
        let samples = HALF_INFLUENCE_SAMPLES as usize;
        let half = skill_of(&card("m", samples, Some(0.15), None));
        let full = skill_of(&card("m", 1_000_000, Some(0.15), None));

        let half_effect = half.multiplier - 1.0;
        let full_effect = full.multiplier - 1.0;
        assert!(
            (half_effect / full_effect - 0.5).abs() < 0.02,
            "half-influence was {:.3} of full",
            half_effect / full_effect
        );
    }

    #[test]
    fn no_record_however_extreme_can_zero_a_model_out_or_let_one_run_away() {
        // A model at the floor still contributes and still shows its weight,
        // which is what lets a reader see it has been demoted rather than
        // watch it vanish from a consensus it used to be part of.
        let terrible = skill_of(&card("m", 100_000, Some(1.0), None));
        let perfect = skill_of(&card("m", 100_000, Some(0.0), None));

        assert_eq!(terrible.multiplier, MIN_MULTIPLIER);
        assert_eq!(perfect.multiplier, MAX_MULTIPLIER);
        // The floor itself has to stay above zero, or a bad enough
        // record would silently remove a model from the consensus.
        const { assert!(MIN_MULTIPLIER > 0.0) };
    }

    #[test]
    fn brier_is_preferred_over_accuracy_when_both_are_present() {
        // The failure this ordering prevents: a model that says "55% up" on
        // everything posts a fine hit rate while carrying no information.
        // Its Brier score exposes that, and its accuracy does not.
        let hedger = card("hedger", 1_000, Some(0.30), Some(0.62));
        let skill = skill_of(&hedger);

        assert_eq!(skill.basis, SkillBasis::Brier);
        assert!(
            skill.multiplier < 1.0,
            "a hedger was promoted on its hit rate: {}",
            skill.multiplier
        );
    }

    #[test]
    fn accuracy_is_used_when_there_is_no_brier_score() {
        let skill = skill_of(&card("m", 1_000, None, Some(0.65)));
        assert_eq!(skill.basis, SkillBasis::DirectionAccuracy);
        assert!(skill.multiplier > 1.0);
    }

    #[test]
    fn the_two_bases_agree_on_what_a_given_edge_is_worth() {
        // A Brier improvement of 0.05 and an accuracy of 55% both represent a
        // modest edge; if the scalings disagreed, a model would be promoted or
        // demoted by which statistic happened to be available.
        let by_brier = skill_of(&card("m", 1_000, Some(0.20), None));
        let by_accuracy = skill_of(&card("m", 1_000, None, Some(0.55)));
        assert!((by_brier.multiplier - by_accuracy.multiplier).abs() < 1e-9);
    }

    #[test]
    fn a_table_adjusts_the_prior_it_is_given() {
        let table = SkillTable::from_scorecards(&[
            card("good", 1_000, Some(0.15), None),
            card("poor", 1_000, Some(0.35), None),
        ]);

        assert!(table.adjust("good", 0.30) > 0.30);
        assert!(table.adjust("poor", 0.30) < 0.30);
        // Untouched: an unknown model is unmeasured, not penalised.
        assert_eq!(table.adjust("unknown", 0.30), 0.30);
    }

    #[test]
    fn entries_come_back_in_a_stable_order() {
        // They are shown in a UI; an order that shuffles between requests
        // reads as the standings having changed.
        let table = SkillTable::from_scorecards(&[
            card("zeta", 1_000, Some(0.2), None),
            card("alpha", 1_000, Some(0.2), None),
        ]);
        let names: Vec<String> = table
            .entries()
            .into_iter()
            .map(|entry| entry.model)
            .collect();
        assert_eq!(names, vec!["alpha".to_string(), "zeta".to_string()]);
    }
}
