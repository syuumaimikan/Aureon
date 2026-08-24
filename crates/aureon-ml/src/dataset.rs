//! Splitting and scaling, without leaking the future into the past.
//!
//! Two rules, both of which are easy to break by accident and both of which
//! silently inflate backtest scores when broken:
//!
//! 1. **Splits are chronological, never random.** Shuffling before splitting
//!    lets the model train on bars that come after its validation bars.
//! 2. **Scalers are fitted on the training split only.** Computing a mean and
//!    standard deviation over the whole dataset tells the model something
//!    about the validation period's distribution.
//!
//! A gap of `horizon` bars is also dropped between train and validation:
//! without it, the last training samples have targets that reach into the
//! validation window.

use serde::{Deserialize, Serialize};

use crate::features::{Sample, FEATURE_DIM};

/// Per-feature standardization fitted on a training split.
///
/// The **target** is standardized too, and that is not cosmetic. Log returns
/// over a short horizon are on the order of 1e-3, while a freshly initialized
/// linear head emits values on the order of 1e-1. Training against raw targets
/// leaves the mean head two orders of magnitude out of range, and the variance
/// head can lower the likelihood faster by inflating uncertainty than the mean
/// head can by getting closer — so training stalls almost immediately.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureScaler {
    pub means: Vec<f64>,
    pub std_devs: Vec<f64>,
    /// Mean of the training targets.
    #[serde(default)]
    pub target_mean: f64,
    /// Standard deviation of the training targets.
    pub target_std: f64,
}

impl FeatureScaler {
    /// Fit on `samples`. Call this with the training split only.
    pub fn fit(samples: &[Sample]) -> Self {
        let width = samples
            .first()
            .map(|sample| sample.features.len())
            .unwrap_or(FEATURE_DIM);
        let count = samples.len().max(1) as f64;

        let mut means = vec![0.0; width];
        for sample in samples {
            for (index, value) in sample.features.iter().enumerate() {
                means[index] += value / count;
            }
        }

        let mut variances = vec![0.0; width];
        for sample in samples {
            for (index, value) in sample.features.iter().enumerate() {
                variances[index] += (value - means[index]).powi(2) / count;
            }
        }

        // A constant feature has zero variance; scaling by it would divide by
        // zero, so it is left unscaled instead.
        let std_devs = variances
            .into_iter()
            .map(|variance| {
                let deviation = variance.sqrt();
                if deviation < 1e-9 {
                    1.0
                } else {
                    deviation
                }
            })
            .collect();

        let target_mean = samples.iter().map(|sample| sample.target).sum::<f64>() / count;
        let target_std = (samples
            .iter()
            .map(|sample| (sample.target - target_mean).powi(2))
            .sum::<f64>()
            / count)
            .sqrt()
            .max(1e-9);

        Self {
            means,
            std_devs,
            target_mean,
            target_std,
        }
    }

    /// Standardize a target for training.
    pub fn transform_target(&self, target: f64) -> f64 {
        (target - self.target_mean) / self.target_std
    }

    /// Undo [`Self::transform_target`] on a predicted mean.
    pub fn inverse_transform_target(&self, scaled: f64) -> f64 {
        scaled * self.target_std + self.target_mean
    }

    /// Undo the scaling on a predicted standard deviation.
    ///
    /// Spread scales by the factor alone; the shift does not apply.
    pub fn inverse_transform_deviation(&self, scaled: f64) -> f64 {
        scaled * self.target_std
    }

    pub fn transform(&self, features: &[f64]) -> Vec<f64> {
        features
            .iter()
            .enumerate()
            .map(|(index, value)| {
                let mean = self.means.get(index).copied().unwrap_or(0.0);
                let deviation = self.std_devs.get(index).copied().unwrap_or(1.0);
                ((value - mean) / deviation).clamp(-8.0, 8.0)
            })
            .collect()
    }
}

/// A chronological train/validation split with the scaler already fitted.
#[derive(Debug, Clone)]
pub struct Dataset {
    pub train_features: Vec<Vec<f64>>,
    /// Raw log-return targets, for metrics a human reads.
    pub train_targets: Vec<f64>,
    /// Standardized targets, for the loss.
    pub train_targets_scaled: Vec<f64>,
    pub validation_features: Vec<Vec<f64>>,
    pub validation_targets: Vec<f64>,
    pub validation_targets_scaled: Vec<f64>,
    pub scaler: FeatureScaler,
}

impl Dataset {
    pub fn train_len(&self) -> usize {
        self.train_targets.len()
    }

    pub fn validation_len(&self) -> usize {
        self.validation_targets.len()
    }
}

/// Split `samples` chronologically and standardize using training statistics.
///
/// `validation_fraction` is the share of the *latest* samples held out.
/// `horizon` is the target horizon, used to size the embargo gap.
///
/// Returns `None` when either split would be too small to be meaningful.
pub fn build_dataset(
    mut samples: Vec<Sample>,
    validation_fraction: f64,
    horizon: usize,
) -> Option<Dataset> {
    if samples.len() < 64 {
        return None;
    }

    // Samples arrive in order, but sort defensively: a silently unsorted input
    // would break the chronological guarantee without any visible error.
    samples.sort_by_key(|sample| sample.index);

    let validation_fraction = validation_fraction.clamp(0.05, 0.5);
    let validation_count = ((samples.len() as f64) * validation_fraction).round() as usize;
    if validation_count < 8 {
        return None;
    }

    let validation_start = samples.len() - validation_count;
    // Embargo: the last `horizon` training samples have targets that land
    // inside the validation window, so they are dropped entirely.
    let train_end = validation_start.saturating_sub(horizon);
    if train_end < 32 {
        return None;
    }

    let train_samples = &samples[..train_end];
    let validation_samples = &samples[validation_start..];
    let scaler = FeatureScaler::fit(train_samples);

    let train_targets: Vec<f64> = train_samples.iter().map(|sample| sample.target).collect();
    let validation_targets: Vec<f64> = validation_samples
        .iter()
        .map(|sample| sample.target)
        .collect();

    Some(Dataset {
        train_features: train_samples
            .iter()
            .map(|sample| scaler.transform(&sample.features))
            .collect(),
        train_targets_scaled: train_targets
            .iter()
            .map(|target| scaler.transform_target(*target))
            .collect(),
        train_targets,
        validation_features: validation_samples
            .iter()
            .map(|sample| scaler.transform(&sample.features))
            .collect(),
        validation_targets_scaled: validation_targets
            .iter()
            .map(|target| scaler.transform_target(*target))
            .collect(),
        validation_targets,
        scaler,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(index: usize, value: f64) -> Sample {
        Sample {
            index,
            features: vec![value; FEATURE_DIM],
            target: value / 100.0,
        }
    }

    fn samples(count: usize) -> Vec<Sample> {
        (0..count)
            .map(|index| sample(index, index as f64))
            .collect()
    }

    #[test]
    fn split_is_chronological() {
        let dataset = build_dataset(samples(200), 0.2, 5).expect("dataset should build");

        // Training targets all come from lower indices than validation ones,
        // because the source values increase monotonically with index.
        let max_train = dataset
            .train_targets
            .iter()
            .copied()
            .fold(f64::MIN, f64::max);
        let min_validation = dataset
            .validation_targets
            .iter()
            .copied()
            .fold(f64::MAX, f64::min);

        assert!(
            max_train < min_validation,
            "validation set contains samples from before the split"
        );
    }

    #[test]
    fn an_embargo_gap_separates_the_splits() {
        let horizon = 10;
        let dataset = build_dataset(samples(200), 0.2, horizon).expect("dataset should build");

        let total = dataset.train_len() + dataset.validation_len();
        assert_eq!(
            total,
            200 - horizon,
            "expected {horizon} embargoed samples to be dropped"
        );
    }

    #[test]
    fn scaler_is_fitted_on_training_data_only() {
        let dataset = build_dataset(samples(200), 0.2, 5).expect("dataset should build");

        // If the scaler had seen the validation split, its mean would sit near
        // the middle of the full range instead of the middle of the training
        // range.
        let training_midpoint = (dataset.train_len() as f64) / 2.0;
        assert!(
            (dataset.scaler.means[0] - training_midpoint).abs() < 5.0,
            "scaler mean {} suggests it saw validation data",
            dataset.scaler.means[0]
        );
    }

    #[test]
    fn transform_standardizes_training_features() {
        let dataset = build_dataset(samples(200), 0.2, 5).expect("dataset should build");
        let mean = dataset
            .train_features
            .iter()
            .map(|row| row[0])
            .sum::<f64>()
            / dataset.train_len() as f64;

        assert!(mean.abs() < 1e-6, "scaled training mean was {mean}");
    }

    #[test]
    fn constant_features_do_not_produce_nan() {
        let constant: Vec<Sample> = (0..200)
            .map(|index| Sample {
                index,
                features: vec![7.0; FEATURE_DIM],
                target: 0.01,
            })
            .collect();

        let dataset = build_dataset(constant, 0.2, 5).expect("dataset should build");
        assert!(dataset
            .train_features
            .iter()
            .all(|row| row.iter().all(|value| value.is_finite())));
    }

    #[test]
    fn scaled_training_targets_are_standardized() {
        let dataset = build_dataset(samples(200), 0.2, 5).expect("dataset should build");
        let count = dataset.train_targets_scaled.len() as f64;
        let mean = dataset.train_targets_scaled.iter().sum::<f64>() / count;
        let deviation = (dataset
            .train_targets_scaled
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / count)
            .sqrt();

        assert!(mean.abs() < 1e-9, "scaled target mean was {mean}");
        assert!(
            (deviation - 1.0).abs() < 1e-6,
            "scaled target deviation was {deviation}"
        );
    }

    #[test]
    fn target_scaling_round_trips() {
        let dataset = build_dataset(samples(200), 0.2, 5).expect("dataset should build");
        for target in dataset.validation_targets.iter().take(10) {
            let scaled = dataset.scaler.transform_target(*target);
            let restored = dataset.scaler.inverse_transform_target(scaled);
            assert!((restored - target).abs() < 1e-9);
        }
    }

    #[test]
    fn rejects_datasets_that_are_too_small() {
        assert!(build_dataset(samples(40), 0.2, 5).is_none());
    }

    #[test]
    fn unsorted_input_is_ordered_before_splitting() {
        let mut unsorted = samples(200);
        unsorted.reverse();

        let dataset = build_dataset(unsorted, 0.2, 5).expect("dataset should build");
        let max_train = dataset
            .train_targets
            .iter()
            .copied()
            .fold(f64::MIN, f64::max);
        let min_validation = dataset
            .validation_targets
            .iter()
            .copied()
            .fold(f64::MAX, f64::min);

        assert!(max_train < min_validation);
    }
}
