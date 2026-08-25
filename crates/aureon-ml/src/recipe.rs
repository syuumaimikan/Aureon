//! Reproducible training runs.
//!
//! A recipe is a JSON file describing *exactly* how a set of models was
//! trained: which instruments, which timeframe, how much history, and every
//! hyper-parameter. Training from a recipe rather than from a pile of shell
//! flags means a result can be reproduced months later, and a change in
//! measured skill can be attributed to the change that caused it.
//!
//! Recipes live in `ai/training/recipes/`; reports land in
//! `ai/training/reports/`.

use std::path::Path;

use aureon_core::{AssetClass, InstrumentId, Timeframe};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    error::{MlError, Result},
    train::{TrainingConfig, TrainingReport},
};

/// One instrument in a recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeInstrument {
    pub symbol: String,
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
}

impl RecipeInstrument {
    /// Resolve into a domain instrument, rejecting an unparseable asset class
    /// rather than silently defaulting to equities.
    pub fn to_instrument(&self) -> Result<InstrumentId> {
        let asset_class = self.asset_class.parse::<AssetClass>().map_err(|_| {
            MlError::InvalidRecipe(format!(
                "{}: unsupported asset class '{}'",
                self.symbol, self.asset_class
            ))
        })?;

        let mut instrument = InstrumentId::new(&self.symbol, asset_class);
        if let Some(exchange) = self.exchange.as_deref().filter(|v| !v.trim().is_empty()) {
            instrument = instrument.with_exchange(exchange);
        }
        Ok(instrument)
    }
}

/// A complete, reproducible training specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainingRecipe {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Bar size, e.g. `d1` or `h1`.
    pub timeframe: String,
    /// Historical bars to fetch per instrument.
    pub bars: usize,
    /// Bars ahead to predict.
    pub horizon: usize,
    /// Share of the most recent samples held out for validation.
    #[serde(default = "default_validation_fraction")]
    pub validation_fraction: f64,
    #[serde(default)]
    pub training: TrainingConfig,
    pub instruments: Vec<RecipeInstrument>,
}

fn default_validation_fraction() -> f64 {
    0.2
}

impl TrainingRecipe {
    pub fn from_json(json: &str) -> Result<Self> {
        let recipe: Self = serde_json::from_str(json)
            .map_err(|error| MlError::InvalidRecipe(error.to_string()))?;
        recipe.validate()?;
        Ok(recipe)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let json = std::fs::read_to_string(path)
            .map_err(|error| MlError::Io(format!("{}: {error}", path.display())))?;
        Self::from_json(&json)
    }

    pub fn timeframe(&self) -> Result<Timeframe> {
        self.timeframe.parse::<Timeframe>().map_err(|_| {
            MlError::InvalidRecipe(format!("unsupported timeframe '{}'", self.timeframe))
        })
    }

    /// Reject a recipe that could not produce a usable model, before spending
    /// minutes fetching data for it.
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(MlError::InvalidRecipe("name must not be empty".to_string()));
        }
        if self.instruments.is_empty() {
            return Err(MlError::InvalidRecipe(
                "recipe lists no instruments".to_string(),
            ));
        }
        self.timeframe()?;

        if self.horizon == 0 || self.horizon > 60 {
            return Err(MlError::InvalidRecipe(
                "horizon must be between 1 and 60 bars".to_string(),
            ));
        }
        if !(0.05..=0.5).contains(&self.validation_fraction) {
            return Err(MlError::InvalidRecipe(
                "validation_fraction must be between 0.05 and 0.5".to_string(),
            ));
        }

        // A sample needs MIN_HISTORY bars of lookback plus the horizon, and a
        // usable split needs many samples on top of that.
        let minimum_bars = crate::features::MIN_HISTORY + self.horizon + 100;
        if self.bars < minimum_bars {
            return Err(MlError::InvalidRecipe(format!(
                "bars must be at least {minimum_bars} for a horizon of {}",
                self.horizon
            )));
        }

        for instrument in &self.instruments {
            instrument.to_instrument()?;
        }

        Ok(())
    }
}

/// What happened for one instrument in a batch run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeOutcome {
    pub symbol: String,
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
    pub succeeded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candles_used: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<TrainingReport>,
    /// Why this instrument was skipped, when it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The result of running a whole recipe.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeReport {
    pub recipe_name: String,
    pub timeframe: String,
    pub horizon: usize,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub outcomes: Vec<RecipeOutcome>,
    pub summary: RecipeSummary,
}

/// Aggregate numbers over a batch run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeSummary {
    pub attempted: usize,
    pub trained: usize,
    pub failed: usize,
    /// How many models beat predicting the training mean out of sample.
    pub beat_baseline: usize,
    pub mean_skill_score: f64,
    pub median_skill_score: f64,
    pub mean_directional_accuracy: f64,
    pub best_symbol: Option<String>,
    pub best_skill_score: Option<f64>,
}

/// Summarize a batch run.
///
/// Failed instruments are excluded from the score averages — folding a
/// missing model in as a zero would flatter or punish the batch depending on
/// nothing more than how many symbols had a data outage.
pub fn summarize(outcomes: &[RecipeOutcome]) -> RecipeSummary {
    let succeeded: Vec<&RecipeOutcome> = outcomes
        .iter()
        .filter(|outcome| outcome.succeeded && outcome.report.is_some())
        .collect();

    let mut skills: Vec<f64> = succeeded
        .iter()
        .filter_map(|outcome| outcome.report.as_ref().map(|report| report.skill_score))
        .collect();

    let mean_skill_score = if skills.is_empty() {
        0.0
    } else {
        skills.iter().sum::<f64>() / skills.len() as f64
    };

    skills.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let median_skill_score = match skills.len() {
        0 => 0.0,
        length if length % 2 == 1 => skills[length / 2],
        length => (skills[length / 2 - 1] + skills[length / 2]) / 2.0,
    };

    let mean_directional_accuracy = if succeeded.is_empty() {
        0.0
    } else {
        succeeded
            .iter()
            .filter_map(|outcome| {
                outcome
                    .report
                    .as_ref()
                    .map(|report| report.directional_accuracy)
            })
            .sum::<f64>()
            / succeeded.len() as f64
    };

    let best = succeeded.iter().max_by(|left, right| {
        let left_score = left
            .report
            .as_ref()
            .map(|r| r.skill_score)
            .unwrap_or(f64::MIN);
        let right_score = right
            .report
            .as_ref()
            .map(|r| r.skill_score)
            .unwrap_or(f64::MIN);
        left_score
            .partial_cmp(&right_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    RecipeSummary {
        attempted: outcomes.len(),
        trained: succeeded.len(),
        failed: outcomes.len() - succeeded.len(),
        beat_baseline: succeeded
            .iter()
            .filter(|outcome| {
                outcome
                    .report
                    .as_ref()
                    .map(|report| report.skill_score > 0.0)
                    .unwrap_or(false)
            })
            .count(),
        mean_skill_score,
        median_skill_score,
        mean_directional_accuracy,
        best_symbol: best.map(|outcome| outcome.symbol.clone()),
        best_skill_score: best
            .and_then(|outcome| outcome.report.as_ref().map(|report| report.skill_score)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_json() -> String {
        r#"{
            "name": "test-recipe",
            "description": "unit test",
            "timeframe": "d1",
            "bars": 700,
            "horizon": 5,
            "instruments": [
                { "symbol": "7203", "asset_class": "stock", "exchange": "TSE" },
                { "symbol": "BTCUSD", "asset_class": "crypto" }
            ]
        }"#
        .to_string()
    }

    fn outcome(symbol: &str, skill: f64, directional: f64) -> RecipeOutcome {
        RecipeOutcome {
            symbol: symbol.to_string(),
            asset_class: "stock".to_string(),
            exchange: None,
            succeeded: true,
            model_version: Some(format!("aureon-net-{symbol}")),
            candles_used: Some(700),
            report: Some(TrainingReport {
                epochs_run: 40,
                best_epoch: 20,
                train_loss: 0.1,
                validation_loss: 0.2,
                validation_mse: 0.001,
                baseline_mse: 0.0011,
                skill_score: skill,
                directional_accuracy: directional,
                train_samples: 500,
                validation_samples: 120,
            }),
            error: None,
        }
    }

    fn failure(symbol: &str) -> RecipeOutcome {
        RecipeOutcome {
            symbol: symbol.to_string(),
            asset_class: "stock".to_string(),
            exchange: None,
            succeeded: false,
            model_version: None,
            candles_used: None,
            report: None,
            error: Some("no data".to_string()),
        }
    }

    #[test]
    fn parses_a_valid_recipe() {
        let recipe = TrainingRecipe::from_json(&valid_json()).expect("should parse");
        assert_eq!(recipe.name, "test-recipe");
        assert_eq!(recipe.instruments.len(), 2);
        assert_eq!(recipe.timeframe().unwrap(), Timeframe::D1);
        // Defaults fill in when omitted.
        assert!((recipe.validation_fraction - 0.2).abs() < 1e-9);
    }

    #[test]
    fn resolves_instruments_with_and_without_an_exchange() {
        let recipe = TrainingRecipe::from_json(&valid_json()).unwrap();
        let toyota = recipe.instruments[0].to_instrument().unwrap();
        assert_eq!(toyota.symbol, "7203");
        assert_eq!(toyota.exchange.as_deref(), Some("TSE"));

        let bitcoin = recipe.instruments[1].to_instrument().unwrap();
        assert_eq!(bitcoin.asset_class, AssetClass::Crypto);
        assert!(bitcoin.exchange.is_none());
    }

    #[test]
    fn rejects_an_empty_instrument_list() {
        let json = valid_json().replace(
            r#""instruments": [
                { "symbol": "7203", "asset_class": "stock", "exchange": "TSE" },
                { "symbol": "BTCUSD", "asset_class": "crypto" }
            ]"#,
            r#""instruments": []"#,
        );
        assert!(TrainingRecipe::from_json(&json).is_err());
    }

    #[test]
    fn rejects_too_little_history_for_the_horizon() {
        let json = valid_json().replace(r#""bars": 700"#, r#""bars": 120"#);
        let error = TrainingRecipe::from_json(&json).expect_err("should reject");
        assert!(matches!(error, MlError::InvalidRecipe(_)));
    }

    #[test]
    fn rejects_an_unsupported_timeframe() {
        let json = valid_json().replace(r#""timeframe": "d1""#, r#""timeframe": "fortnight""#);
        assert!(TrainingRecipe::from_json(&json).is_err());
    }

    #[test]
    fn rejects_an_unsupported_asset_class() {
        let json = valid_json().replace(r#""asset_class": "crypto""#, r#""asset_class": "tulips""#);
        assert!(TrainingRecipe::from_json(&json).is_err());
    }

    #[test]
    fn rejects_a_validation_fraction_outside_its_range() {
        let json = valid_json().replace(
            r#""horizon": 5,"#,
            r#""horizon": 5, "validation_fraction": 0.95,"#,
        );
        assert!(TrainingRecipe::from_json(&json).is_err());
    }

    #[test]
    fn recipes_round_trip_through_json() {
        let recipe = TrainingRecipe::from_json(&valid_json()).unwrap();
        let json = serde_json::to_string(&recipe).unwrap();
        let restored = TrainingRecipe::from_json(&json).unwrap();
        assert_eq!(recipe, restored);
    }

    #[test]
    fn summary_counts_successes_and_failures() {
        let summary = summarize(&[
            outcome("A", 0.02, 0.55),
            outcome("B", -0.01, 0.48),
            failure("C"),
        ]);

        assert_eq!(summary.attempted, 3);
        assert_eq!(summary.trained, 2);
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.beat_baseline, 1);
    }

    #[test]
    fn summary_excludes_failures_from_the_averages() {
        let with_failure = summarize(&[outcome("A", 0.04, 0.6), failure("B")]);
        let without = summarize(&[outcome("A", 0.04, 0.6)]);

        assert!((with_failure.mean_skill_score - without.mean_skill_score).abs() < 1e-9);
    }

    #[test]
    fn summary_reports_the_median_not_just_the_mean() {
        // One outlier drags the mean but not the median.
        let summary = summarize(&[
            outcome("A", 0.01, 0.5),
            outcome("B", 0.02, 0.5),
            outcome("C", 5.0, 0.5),
        ]);

        assert!((summary.median_skill_score - 0.02).abs() < 1e-9);
        assert!(summary.mean_skill_score > 1.0);
    }

    #[test]
    fn summary_names_the_best_model() {
        let summary = summarize(&[outcome("A", 0.01, 0.5), outcome("B", 0.09, 0.5)]);
        assert_eq!(summary.best_symbol.as_deref(), Some("B"));
        assert!((summary.best_skill_score.unwrap() - 0.09).abs() < 1e-9);
    }

    #[test]
    fn summary_of_nothing_is_all_zero() {
        let summary = summarize(&[]);
        assert_eq!(summary.trained, 0);
        assert_eq!(summary.mean_skill_score, 0.0);
        assert!(summary.best_symbol.is_none());
    }
}
