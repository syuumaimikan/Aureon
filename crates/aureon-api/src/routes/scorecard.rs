//! How the models are actually doing.
//!
//! # What this deliberately does not do
//!
//! It does not rank models by accuracy alone. A model that says "60% up" on
//! everything can be right 60% of the time and carry no information, and a
//! leaderboard sorted on that number would promote it. Accuracy, Brier score,
//! interval coverage and calibration error are all returned, and the client
//! is expected to show them together.
//!
//! It also refuses to report a rate at all below a sample size — see
//! [`aureon_prediction::scorecard::MIN_SAMPLE`]. A percentage over four
//! forecasts is noise wearing a statistic's clothing, and the one place it
//! would be read is a screen deciding whether to trust the model.

use std::sync::Arc;

use aureon_prediction::scorecard::{score, RecordedPrediction, Scorecard, MIN_SAMPLE};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{error::ApiError, state::AppState};

/// How many forecasts back a scorecard looks.
const WINDOW: i64 = 2_000;

#[derive(Debug, Deserialize)]
pub struct ScorecardQuery {
    /// One model, or every model the ledger holds.
    pub model: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ScorecardResponse {
    pub models: Vec<Scorecard>,
    /// How many resolved forecasts a model needs before any rate is shown.
    pub min_sample: usize,
    /// True when nothing is being recorded at all, which is a property of the
    /// deployment rather than of the models. Without this a client would show
    /// "no track record", which says something false about the model.
    pub recording_disabled: bool,
}

pub async fn get_scorecard(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ScorecardQuery>,
) -> Result<Json<ScorecardResponse>, ApiError> {
    let internal =
        |error: aureon_data::predictions::LedgerError| ApiError::InternalMessage(error.to_string());

    let models = match query.model {
        Some(model) => vec![model],
        None => state.predictions.models().await.map_err(internal)?,
    };

    let mut cards = Vec::with_capacity(models.len());
    for model in &models {
        let history: Vec<RecordedPrediction> = state
            .predictions
            .for_model(model, WINDOW)
            .await
            .map_err(internal)?;
        cards.push(score(model, &history));
    }

    // Best-calibrated first, then by sample size. Not by accuracy: a model
    // that hedges everything can top an accuracy table while telling you
    // nothing, and the order a list is shown in is itself a recommendation.
    cards.sort_by(|left, right| {
        match (left.calibration_error, right.calibration_error) {
            (Some(a), Some(b)) => a
                .partial_cmp(&b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.resolved.cmp(&left.resolved)),
            // A model with no calibration yet sorts below one that has it,
            // rather than above it by virtue of having no known flaws.
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => right.resolved.cmp(&left.resolved),
        }
    });

    Ok(Json(ScorecardResponse {
        models: cards,
        min_sample: MIN_SAMPLE,
        recording_disabled: state.database_pool.is_none(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aureon_prediction::scorecard::CalibrationBucket;

    fn card(model: &str, calibration_error: Option<f64>, resolved: usize) -> Scorecard {
        Scorecard {
            model: model.to_string(),
            resolved,
            pending: 0,
            direction_accuracy: Some(0.9),
            brier_score: Some(0.2),
            interval_coverage: Some(0.9),
            mean_absolute_error: Some(0.01),
            calibration: vec![CalibrationBucket {
                lower: 0.6,
                upper: 0.7,
                predictions: resolved,
                mean_stated: 0.65,
                actual_rate: 0.65,
            }],
            calibration_error,
        }
    }

    /// The same ordering the handler applies, extracted so it can be checked
    /// without a database.
    fn sorted(mut cards: Vec<Scorecard>) -> Vec<String> {
        cards.sort_by(
            |left, right| match (left.calibration_error, right.calibration_error) {
                (Some(a), Some(b)) => a
                    .partial_cmp(&b)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| right.resolved.cmp(&left.resolved)),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => right.resolved.cmp(&left.resolved),
            },
        );
        cards.into_iter().map(|card| card.model).collect()
    }

    #[test]
    fn the_best_calibrated_model_is_listed_first() {
        // Not the most accurate. A model that hedges everything can top an
        // accuracy table while telling you nothing, and the order a list is
        // shown in is itself a recommendation.
        let order = sorted(vec![
            card("overconfident", Some(0.30), 500),
            card("honest", Some(0.03), 100),
            card("middling", Some(0.12), 900),
        ]);
        assert_eq!(order, vec!["honest", "middling", "overconfident"]);
    }

    #[test]
    fn a_model_with_no_track_record_does_not_outrank_one_with_a_known_flaw() {
        // Having no measured error is not the same as having none.
        let order = sorted(vec![
            card("untested", None, 3),
            card("flawed", Some(0.25), 400),
        ]);
        assert_eq!(order, vec!["flawed", "untested"]);
    }

    #[test]
    fn among_equally_calibrated_models_the_better_tested_one_wins() {
        let order = sorted(vec![
            card("thin", Some(0.05), 30),
            card("thorough", Some(0.05), 800),
        ]);
        assert_eq!(order, vec!["thorough", "thin"]);
    }

    #[test]
    fn the_response_carries_what_a_client_needs_to_explain_an_empty_scorecard() {
        // Both fields matter: without `min_sample` a client shows a blank
        // where a number belongs, and without `recording_disabled` it says
        // "no track record", which is a claim about the model when the truth
        // is that this deployment is not keeping score at all.
        let rendered = serde_json::to_string(&ScorecardResponse {
            models: vec![card("ensemble", None, 0)],
            min_sample: MIN_SAMPLE,
            recording_disabled: true,
        })
        .unwrap();

        assert!(rendered.contains("\"min_sample\""), "{rendered}");
        assert!(
            rendered.contains("\"recording_disabled\":true"),
            "{rendered}"
        );
    }
}
