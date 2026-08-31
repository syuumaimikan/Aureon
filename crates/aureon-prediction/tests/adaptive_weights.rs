//! The ensemble's weights have to move when the record says they should —
//! and not otherwise.
//!
//! The regime prior encodes a belief: momentum matters more in a trend. It is
//! reasonable and untested, identical on an instrument where momentum has
//! worked for two years and one where it never has. These tests check that a
//! measured record adjusts that belief without being allowed to run away with
//! it.

use aureon_core::{AssetClass, Candle, InstrumentId};
use aureon_prediction::{
    scorecard::Scorecard,
    weighting::{SkillBasis, SkillTable},
    MultiModelPredictor, PredictionInput,
};
use aureon_regime::RegimeDetector;
use chrono::{Duration, TimeZone, Utc};
use rust_decimal::Decimal;

fn candles(bars: usize) -> Vec<Candle> {
    let start = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
    let decimal = |value: f64| {
        Decimal::from_f64_retain(value)
            .unwrap_or_default()
            .round_dp(8)
    };

    (0..bars)
        .map(|index| {
            let price = 100.0 + (index as f64 * 0.3).sin() * 6.0 + index as f64 * 0.04;
            Candle {
                timestamp: start + Duration::days(index as i64),
                open: decimal(price),
                high: decimal(price * 1.01),
                low: decimal(price * 0.99),
                close: decimal(price),
                volume: decimal(1_000.0),
            }
        })
        .collect()
}

fn input() -> PredictionInput {
    let candles = candles(300);
    let regime = RegimeDetector::detect(&candles);
    PredictionInput {
        instrument: InstrumentId::new("TEST", AssetClass::Stock),
        candles,
        horizon_minutes: 60 * 24,
        regime,
    }
}

fn card(model: &str, resolved: usize, brier: f64) -> Scorecard {
    Scorecard {
        model: model.to_string(),
        resolved,
        pending: 0,
        direction_accuracy: None,
        brier_score: Some(brier),
        interval_coverage: Some(0.9),
        mean_absolute_error: Some(0.01),
        calibration: Vec::new(),
        calibration_error: None,
    }
}

fn weight_of(comparison: &aureon_prediction::PredictionComparison, model: &str) -> f64 {
    comparison
        .candidates
        .iter()
        .find(|candidate| candidate.model_key == model)
        .expect("model is a candidate")
        .weight
}

#[test]
fn without_a_record_the_prior_is_used_unchanged() {
    let comparison = MultiModelPredictor::compare(input());
    for candidate in &comparison.candidates {
        assert_eq!(
            candidate.weight, candidate.prior_weight,
            "{} was adjusted with no record to adjust it by",
            candidate.model_key
        );
        assert!(candidate.skill.is_none());
    }
}

#[test]
fn a_poor_record_demotes_a_model_and_a_good_one_promotes_it() {
    let skills = SkillTable::from_scorecards(&[
        card("momentum-v1", 2_000, 0.35),
        card("mean-reversion-v1", 2_000, 0.15),
    ]);

    let plain = MultiModelPredictor::compare(input());
    let adjusted = MultiModelPredictor::compare_with_skills(input(), &skills);

    assert!(weight_of(&adjusted, "momentum-v1") < weight_of(&plain, "momentum-v1"));
    assert!(weight_of(&adjusted, "mean-reversion-v1") > weight_of(&plain, "mean-reversion-v1"));
}

#[test]
fn a_model_with_no_scorecard_is_left_alone_rather_than_penalised() {
    // Absence of a record is not evidence of a bad one, and a new model must
    // not be quietly demoted for being new.
    let skills = SkillTable::from_scorecards(&[card("momentum-v1", 2_000, 0.35)]);

    let plain = MultiModelPredictor::compare(input());
    let adjusted = MultiModelPredictor::compare_with_skills(input(), &skills);

    assert_eq!(
        weight_of(&adjusted, "baseline-v2"),
        weight_of(&plain, "baseline-v2")
    );
}

#[test]
fn a_demoted_model_stays_visible_with_its_prior_shown_beside_it() {
    // The reason both numbers are reported: a weight that is simply smaller
    // than it used to be tells a reader nothing. Seeing the prior next to it
    // is what makes the demotion legible.
    let skills = SkillTable::from_scorecards(&[card("momentum-v1", 5_000, 0.45)]);
    let comparison = MultiModelPredictor::compare_with_skills(input(), &skills);

    let demoted = comparison
        .candidates
        .iter()
        .find(|candidate| candidate.model_key == "momentum-v1")
        .unwrap();

    assert!(
        demoted.weight > 0.0,
        "a demoted model must still contribute"
    );
    assert!(demoted.weight < demoted.prior_weight);
    let skill = demoted.skill.as_ref().expect("the record is reported");
    assert_eq!(skill.basis, SkillBasis::Brier);
    assert_eq!(skill.samples, 5_000);
}

#[test]
fn even_a_catastrophic_record_leaves_every_model_in_the_ensemble() {
    // A model silently vanishing from a consensus it used to be part of is
    // worse than a demoted one: the consensus looks unchanged.
    let skills = SkillTable::from_scorecards(&[
        card("baseline-v2", 100_000, 1.0),
        card("momentum-v1", 100_000, 1.0),
        card("mean-reversion-v1", 100_000, 1.0),
        card("regime-aware-v1", 100_000, 1.0),
        card("statistical-v1", 100_000, 1.0),
    ]);

    let comparison = MultiModelPredictor::compare_with_skills(input(), &skills);
    assert_eq!(
        comparison.consensus.active_models,
        comparison.candidates.len()
    );
    for candidate in &comparison.candidates {
        assert!(candidate.weight > 0.0, "{} was zeroed", candidate.model_key);
    }
}

#[test]
fn a_young_record_barely_moves_the_ensemble() {
    // One lucky run must not take over. Twenty resolved forecasts is the
    // threshold at which a rate is reported at all, and it should still
    // count for very little.
    let brief = SkillTable::from_scorecards(&[card("momentum-v1", 20, 0.05)]);
    let long = SkillTable::from_scorecards(&[card("momentum-v1", 5_000, 0.05)]);

    let plain = weight_of(&MultiModelPredictor::compare(input()), "momentum-v1");
    let with_brief = weight_of(
        &MultiModelPredictor::compare_with_skills(input(), &brief),
        "momentum-v1",
    );
    let with_long = weight_of(
        &MultiModelPredictor::compare_with_skills(input(), &long),
        "momentum-v1",
    );

    assert!((with_brief - plain).abs() < (with_long - plain).abs() / 3.0);
}

#[test]
fn the_weighting_changes_the_consensus_it_feeds() {
    // If adjusting weights did not move the blended forecast, the whole
    // mechanism would be decorative.
    let promote_reversion = SkillTable::from_scorecards(&[card("mean-reversion-v1", 5_000, 0.05)]);
    let promote_momentum = SkillTable::from_scorecards(&[card("momentum-v1", 5_000, 0.05)]);

    let one = MultiModelPredictor::compare_with_skills(input(), &promote_reversion);
    let two = MultiModelPredictor::compare_with_skills(input(), &promote_momentum);

    assert_ne!(
        one.ensemble_prediction.expected_return,
        two.ensemble_prediction.expected_return
    );
}
