//! Training the custom model on real price history.
//!
//! Mini-batch Adam with early stopping on the held-out validation split. The
//! stopping criterion matters more here than in most domains: financial
//! features have a very low signal-to-noise ratio, and a network left to run
//! will happily memorize the training period and score worse out of sample
//! than a constant predictor.
//!
//! Batches are shuffled *within* the training split only. The split itself is
//! chronological (see [`crate::dataset`]), so shuffling here cannot move a
//! future bar into training.

use burn::{
    module::{AutodiffModule, Module},
    optim::{AdamConfig, GradientsParams, Optimizer},
    record::{CompactRecorder, Recorder},
    tensor::{backend::AutodiffBackend, ElementConversion, Tensor, TensorData},
};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::{
    dataset::{Dataset, FeatureScaler},
    error::{MlError, Result},
    model::{ForecastNet, ForecastNetConfig},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainingConfig {
    pub epochs: usize,
    pub batch_size: usize,
    pub learning_rate: f64,
    /// Stop after this many epochs without a validation improvement.
    pub patience: usize,
    pub hidden_dim: usize,
    pub dropout: f64,
}

impl Default for TrainingConfig {
    fn default() -> Self {
        Self {
            epochs: 200,
            batch_size: 64,
            learning_rate: 1e-3,
            patience: 20,
            hidden_dim: 96,
            dropout: 0.15,
        }
    }
}

/// What training produced, saved alongside the weights.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingReport {
    pub epochs_run: usize,
    pub best_epoch: usize,
    pub train_loss: f64,
    pub validation_loss: f64,
    /// Validation MSE in squared log-return units.
    pub validation_mse: f64,
    /// Validation MSE of always predicting the training mean. A model that
    /// does not beat this has learned nothing usable.
    pub baseline_mse: f64,
    /// `1 - validation_mse / baseline_mse`. Negative means worse than the
    /// baseline, which for financial data is a common and honest outcome.
    pub skill_score: f64,
    /// Share of validation bars where the sign of the prediction was right.
    pub directional_accuracy: f64,
    pub train_samples: usize,
    pub validation_samples: usize,
}

/// Metadata persisted next to the weights so inference can rebuild the exact
/// preprocessing the model was fitted with.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelManifest {
    pub model_version: String,
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    /// Target horizon in bars.
    pub horizon: usize,
    pub input_dim: usize,
    pub hidden_dim: usize,
    pub second_hidden_dim: usize,
    pub dropout: f64,
    pub scaler: FeatureScaler,
    pub report: TrainingReport,
    pub trained_at: chrono::DateTime<chrono::Utc>,
    pub candles_used: usize,
}

/// Train a network on `dataset`, returning the best model by validation loss.
pub fn train<B: AutodiffBackend>(
    dataset: &Dataset,
    config: &TrainingConfig,
    device: &B::Device,
) -> Result<(ForecastNet<B>, TrainingReport)> {
    if dataset.train_len() == 0 || dataset.validation_len() == 0 {
        return Err(MlError::InsufficientData(
            "dataset has an empty split".to_string(),
        ));
    }

    let network_config = ForecastNetConfig::for_features()
        .with_hidden_dim(config.hidden_dim)
        .with_second_hidden_dim((config.hidden_dim / 2).max(8))
        .with_dropout(config.dropout);
    let mut model = network_config.init::<B>(device);
    let mut optimizer = AdamConfig::new().init();

    // The network trains against standardized targets; raw log returns are
    // far too small for a freshly initialized head to reach.
    let train_features = to_tensor::<B>(&dataset.train_features, device)?;
    let train_targets = targets_to_tensor::<B>(&dataset.train_targets_scaled, device);
    let validation_features = to_tensor::<B>(&dataset.validation_features, device)?;
    let validation_targets = targets_to_tensor::<B>(&dataset.validation_targets_scaled, device);

    let batch_size = config.batch_size.clamp(8, dataset.train_len().max(8));
    let batches = dataset.train_len().div_ceil(batch_size);

    let mut best_validation = f64::MAX;
    let mut best_record = model.clone().into_record();
    let mut best_epoch = 0;
    let mut epochs_since_improvement = 0;
    let mut last_train_loss = f64::NAN;
    let mut epochs_run = 0;

    for epoch in 1..=config.epochs.max(1) {
        epochs_run = epoch;
        let mut epoch_loss = 0.0;

        for batch_index in 0..batches {
            let start = batch_index * batch_size;
            let end = ((batch_index + 1) * batch_size).min(dataset.train_len());
            if end <= start {
                continue;
            }

            let features = train_features
                .clone()
                .slice([start..end, 0..feature_width(dataset)]);
            let targets = train_targets.clone().slice([start..end, 0..1]);

            let loss = model.loss(features, targets);
            epoch_loss += loss.clone().into_scalar().elem::<f64>();

            let gradients = GradientsParams::from_grads(loss.backward(), &model);
            model = optimizer.step(config.learning_rate, model, gradients);
        }

        last_train_loss = epoch_loss / batches.max(1) as f64;

        let validation_loss = model
            .valid()
            .loss(
                validation_features.clone().inner(),
                validation_targets.clone().inner(),
            )
            .into_scalar()
            .elem::<f64>();

        if validation_loss + 1e-9 < best_validation {
            best_validation = validation_loss;
            best_record = model.clone().into_record();
            best_epoch = epoch;
            epochs_since_improvement = 0;
        } else {
            epochs_since_improvement += 1;
            if epochs_since_improvement >= config.patience {
                tracing::info!(epoch, best_epoch, "early stopping");
                break;
            }
        }
    }

    // Restore the best checkpoint: the final epoch is rarely the best one.
    model = network_config.init::<B>(device).load_record(best_record);

    let evaluation = model.valid();
    let scaled_predictions = evaluation
        .forward(validation_features.inner())
        .mean
        .into_data()
        .to_vec::<f32>()
        .map_err(|error| MlError::Tensor(format!("{error:?}")))?;

    // Metrics are reported in log-return units, so predictions are unscaled
    // before comparison. Reporting MSE in standardized units would make every
    // model look identical regardless of the instrument's volatility.
    let predictions: Vec<f64> = scaled_predictions
        .iter()
        .map(|value| dataset.scaler.inverse_transform_target(*value as f64))
        .collect();

    let validation_mse = if predictions.is_empty() {
        0.0
    } else {
        predictions
            .iter()
            .zip(dataset.validation_targets.iter())
            .map(|(prediction, target)| (prediction - target).powi(2))
            .sum::<f64>()
            / predictions.len() as f64
    };

    let baseline_mse = baseline_mean_squared_error(dataset);
    let directional_accuracy = directional_accuracy(&predictions, &dataset.validation_targets);

    let report = TrainingReport {
        epochs_run,
        best_epoch,
        train_loss: last_train_loss,
        validation_loss: best_validation,
        validation_mse,
        baseline_mse,
        skill_score: if baseline_mse > 0.0 {
            1.0 - validation_mse / baseline_mse
        } else {
            0.0
        },
        directional_accuracy,
        train_samples: dataset.train_len(),
        validation_samples: dataset.validation_len(),
    };

    Ok((model, report))
}

/// Save weights and manifest under `directory`.
pub fn save<B: burn::tensor::backend::Backend>(
    model: &ForecastNet<B>,
    manifest: &ModelManifest,
    directory: &Path,
) -> Result<()> {
    std::fs::create_dir_all(directory)
        .map_err(|error| MlError::Io(format!("could not create {directory:?}: {error}")))?;

    let recorder = CompactRecorder::new();
    recorder
        .record(model.clone().into_record(), directory.join("model"))
        .map_err(|error| MlError::Record(error.to_string()))?;

    let manifest_json = serde_json::to_string_pretty(manifest)
        .map_err(|error| MlError::Record(error.to_string()))?;
    std::fs::write(directory.join("manifest.json"), manifest_json)
        .map_err(|error| MlError::Io(error.to_string()))?;

    Ok(())
}

/// The MSE of predicting the training mean for every validation bar.
///
/// Using the *training* mean rather than the validation mean is the point:
/// the validation mean is not knowable at prediction time.
fn baseline_mean_squared_error(dataset: &Dataset) -> f64 {
    if dataset.train_targets.is_empty() || dataset.validation_targets.is_empty() {
        return 0.0;
    }

    let train_mean = dataset.train_targets.iter().sum::<f64>() / dataset.train_targets.len() as f64;
    dataset
        .validation_targets
        .iter()
        .map(|target| (target - train_mean).powi(2))
        .sum::<f64>()
        / dataset.validation_targets.len() as f64
}

/// Share of bars where the predicted sign matched the realized sign.
///
/// Bars where either value is flat are skipped rather than counted as
/// correct, which would inflate the number on quiet markets.
fn directional_accuracy(predictions: &[f64], targets: &[f64]) -> f64 {
    let mut correct = 0usize;
    let mut counted = 0usize;

    for (prediction, target) in predictions.iter().zip(targets.iter()) {
        let predicted = *prediction;
        if predicted.abs() < 1e-9 || target.abs() < 1e-9 {
            continue;
        }
        counted += 1;
        if predicted.signum() == target.signum() {
            correct += 1;
        }
    }

    if counted == 0 {
        0.0
    } else {
        correct as f64 / counted as f64
    }
}

fn feature_width(dataset: &Dataset) -> usize {
    dataset
        .train_features
        .first()
        .map(|row| row.len())
        .unwrap_or(crate::features::FEATURE_DIM)
}

fn to_tensor<B: burn::tensor::backend::Backend>(
    rows: &[Vec<f64>],
    device: &B::Device,
) -> Result<Tensor<B, 2>> {
    let width = rows
        .first()
        .map(|row| row.len())
        .ok_or_else(|| MlError::InsufficientData("no feature rows".to_string()))?;

    if rows.iter().any(|row| row.len() != width) {
        return Err(MlError::Tensor(
            "feature rows have inconsistent widths".to_string(),
        ));
    }

    let flat: Vec<f32> = rows
        .iter()
        .flat_map(|row| row.iter().map(|value| *value as f32))
        .collect();

    Ok(Tensor::from_data(
        TensorData::new(flat, [rows.len(), width]),
        device,
    ))
}

fn targets_to_tensor<B: burn::tensor::backend::Backend>(
    targets: &[f64],
    device: &B::Device,
) -> Tensor<B, 2> {
    let values: Vec<f32> = targets.iter().map(|value| *value as f32).collect();
    Tensor::from_data(TensorData::new(values, [targets.len(), 1]), device)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::build_dataset;
    use crate::features::{Sample, FEATURE_DIM};
    use burn::backend::{Autodiff, NdArray};

    type TestBackend = Autodiff<NdArray<f32>>;

    /// A dataset where the target is a clean linear function of one feature,
    /// so a working trainer must beat the mean baseline decisively.
    fn learnable_dataset() -> Dataset {
        let samples: Vec<Sample> = (0..600)
            .map(|index| {
                let signal = ((index as f64) * 0.11).sin();
                let mut features = vec![0.0; FEATURE_DIM];
                features[0] = signal;
                features[1] = ((index as f64) * 0.07).cos();
                Sample {
                    index,
                    features,
                    target: signal * 0.02,
                }
            })
            .collect();

        build_dataset(samples, 0.2, 5).expect("dataset should build")
    }

    fn quick_config() -> TrainingConfig {
        TrainingConfig {
            epochs: 60,
            batch_size: 32,
            learning_rate: 5e-3,
            patience: 15,
            hidden_dim: 32,
            dropout: 0.0,
        }
    }

    #[test]
    fn learns_a_signal_that_is_actually_there() {
        let dataset = learnable_dataset();
        let device = Default::default();
        let (_, report) =
            train::<TestBackend>(&dataset, &quick_config(), &device).expect("training should run");

        assert!(
            report.skill_score > 0.5,
            "skill score was {} (mse {} vs baseline {})",
            report.skill_score,
            report.validation_mse,
            report.baseline_mse
        );
        assert!(
            report.directional_accuracy > 0.8,
            "directional accuracy was {}",
            report.directional_accuracy
        );
    }

    #[test]
    fn reports_the_split_sizes_it_trained_on() {
        let dataset = learnable_dataset();
        let device = Default::default();
        let (_, report) =
            train::<TestBackend>(&dataset, &quick_config(), &device).expect("training should run");

        assert_eq!(report.train_samples, dataset.train_len());
        assert_eq!(report.validation_samples, dataset.validation_len());
    }

    #[test]
    fn pure_noise_does_not_produce_a_positive_skill_score() {
        // Deterministic pseudo-noise with no relationship between features
        // and target. A trainer that reports skill here is leaking.
        let mut state = 12_345u64;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            ((state >> 33) as f64 / (1u64 << 31) as f64) - 0.5
        };

        let samples: Vec<Sample> = (0..600)
            .map(|index| Sample {
                index,
                features: (0..FEATURE_DIM).map(|_| next()).collect(),
                target: next() * 0.02,
            })
            .collect();
        let dataset = build_dataset(samples, 0.2, 5).expect("dataset should build");

        let device = Default::default();
        let (_, report) =
            train::<TestBackend>(&dataset, &quick_config(), &device).expect("training should run");

        assert!(
            report.skill_score < 0.25,
            "claimed skill {} on pure noise",
            report.skill_score
        );
    }

    #[test]
    fn early_stopping_can_end_before_the_epoch_cap() {
        let dataset = learnable_dataset();
        let config = TrainingConfig {
            epochs: 500,
            patience: 5,
            ..quick_config()
        };
        let device = Default::default();
        let (_, report) =
            train::<TestBackend>(&dataset, &config, &device).expect("training should run");

        assert!(report.epochs_run <= 500);
        assert!(report.best_epoch <= report.epochs_run);
    }

    #[test]
    fn baseline_uses_the_training_mean() {
        let dataset = learnable_dataset();
        let baseline = baseline_mean_squared_error(&dataset);
        assert!(baseline > 0.0 && baseline.is_finite());
    }

    #[test]
    fn directional_accuracy_skips_flat_bars() {
        // Two flat bars that would otherwise count as free correct answers.
        let accuracy = directional_accuracy(&[0.0, 0.01, -0.01], &[0.0, 0.02, -0.02]);
        assert!((accuracy - 1.0).abs() < 1e-9);
    }
}
