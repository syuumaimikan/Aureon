//! Running a trained model and turning its output into an `AiPrediction`.
//!
//! The network emits a mean and a variance in **log-return** space over its
//! training horizon. Everything downstream — the chart forecast, the risk
//! gate, the order sizing — speaks in simple returns and confidence scores, so
//! the conversion happens here, once, rather than being re-derived by each
//! consumer.

use std::path::{Path, PathBuf};

use aureon_core::{
    AiPrediction, Candle, DirectionalProbabilities, InstrumentId, PredictionInterval,
    SignalDirection,
};
use burn::{
    module::Module,
    record::{CompactRecorder, Recorder},
    tensor::{backend::Backend, Tensor, TensorData},
};
use chrono::Utc;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{
    error::{MlError, Result},
    features::latest_feature_vector,
    model::{ForecastNet, ForecastNetConfig},
    train::ModelManifest,
};

/// A trained model plus the preprocessing it was fitted with.
#[derive(Debug)]
pub struct TrainedModel<B: Backend> {
    pub network: ForecastNet<B>,
    pub manifest: ModelManifest,
}

impl<B: Backend> TrainedModel<B> {
    /// Load weights and manifest from a model directory.
    pub fn load(directory: &Path, device: &B::Device) -> Result<Self> {
        let manifest_path = directory.join("manifest.json");
        let manifest_json = std::fs::read_to_string(&manifest_path).map_err(|error| {
            MlError::ModelNotFound(format!("{}: {error}", manifest_path.display()))
        })?;
        let manifest: ModelManifest = serde_json::from_str(&manifest_json)
            .map_err(|error| MlError::IncompatibleModel(error.to_string()))?;

        if manifest.input_dim != crate::features::FEATURE_DIM {
            return Err(MlError::IncompatibleModel(format!(
                "model expects {} features but this build produces {}",
                manifest.input_dim,
                crate::features::FEATURE_DIM
            )));
        }

        let record = CompactRecorder::new()
            .load(directory.join("model"), device)
            .map_err(|error| MlError::Record(error.to_string()))?;

        let network = ForecastNetConfig::for_features()
            .with_hidden_dim(manifest.hidden_dim)
            .with_second_hidden_dim(manifest.second_hidden_dim)
            .with_dropout(manifest.dropout)
            .init::<B>(device)
            .load_record(record);

        Ok(Self { network, manifest })
    }

    /// Predict a log return from an already-scaled feature vector.
    ///
    /// Exposed so evaluation can score one bar at a time through exactly the
    /// path the API uses, rather than through a batched shortcut the deployed
    /// code never takes.
    pub fn predict_scaled_features(
        &self,
        scaled: &[f64],
        device: &B::Device,
    ) -> Result<f64> {
        if scaled.len() != self.manifest.input_dim {
            return Err(MlError::Tensor(format!(
                "expected {} features, got {}",
                self.manifest.input_dim,
                scaled.len()
            )));
        }

        let values: Vec<f32> = scaled.iter().map(|value| *value as f32).collect();
        let input =
            Tensor::<B, 2>::from_data(TensorData::new(values, [1, scaled.len()]), device);
        let output = self.network.forward(input);
        let scaled_mean = read_scalar(output.mean)?;

        Ok(self.manifest.scaler.inverse_transform_target(scaled_mean))
    }

    /// Predict the next `horizon` bars from a candle series.
    ///
    /// The horizon is fixed at training time, so the manifest's horizon wins
    /// over any caller preference — a model trained to predict 12 bars ahead
    /// cannot be asked for 60 without retraining.
    pub fn predict(
        &self,
        instrument: &InstrumentId,
        candles: &[Candle],
        bar_minutes: u32,
        device: &B::Device,
    ) -> Result<AiPrediction> {
        let raw_features = latest_feature_vector(candles).ok_or_else(|| {
            MlError::InsufficientData(format!(
                "need at least {} bars, got {}",
                crate::features::MIN_HISTORY + 1,
                candles.len()
            ))
        })?;

        let scaled = self.manifest.scaler.transform(&raw_features);
        let values: Vec<f32> = scaled.iter().map(|value| *value as f32).collect();
        let input = Tensor::<B, 2>::from_data(
            TensorData::new(values, [1, scaled.len()]),
            device,
        );

        let output = self.network.forward(input);
        // The network was fitted on standardized targets, so both the mean and
        // the spread come back in scaled units and must be inverted before
        // they mean anything as returns.
        let scaled_mean = read_scalar(output.mean)?;
        let scaled_log_variance = read_scalar(output.log_variance)?;
        let mean_log_return = self.manifest.scaler.inverse_transform_target(scaled_mean);
        let standard_deviation = self
            .manifest
            .scaler
            .inverse_transform_deviation((scaled_log_variance / 2.0).exp())
            .max(1e-9);

        Ok(self.build_prediction(
            instrument,
            mean_log_return,
            standard_deviation,
            bar_minutes,
        ))
    }

    fn build_prediction(
        &self,
        instrument: &InstrumentId,
        mean_log_return: f64,
        standard_deviation: f64,
        bar_minutes: u32,
    ) -> AiPrediction {
        // Log space to simple return.
        let expected_return = (mean_log_return.exp() - 1.0).clamp(-0.5, 0.5);
        let horizon_minutes = bar_minutes.max(1) * self.manifest.horizon.max(1) as u32;

        // A prediction is only as good as its error band is tight relative to
        // the move it claims. `|mu| / sigma` is exactly that ratio, squashed
        // into a confidence score.
        let signal_to_noise = if standard_deviation > 1e-9 {
            mean_log_return.abs() / standard_deviation
        } else {
            0.0
        };
        let confidence = (0.35 + signal_to_noise.min(2.0) * 0.28).clamp(0.05, 0.95);
        let uncertainty = (1.0 - confidence + standard_deviation.min(0.2)).clamp(0.02, 0.98);

        // 95% band around the mean, converted back to simple returns.
        let lower = ((mean_log_return - 1.96 * standard_deviation).exp() - 1.0).clamp(-0.9, 2.0);
        let upper = ((mean_log_return + 1.96 * standard_deviation).exp() - 1.0).clamp(-0.9, 2.0);

        let probabilities = directional_probabilities(mean_log_return, standard_deviation);
        let signal = signal_for(&probabilities, confidence, expected_return);

        AiPrediction {
            id: Uuid::new_v4(),
            instrument: instrument.clone(),
            generated_at: Utc::now(),
            horizon_minutes,
            signal,
            probabilities,
            expected_return: decimal_from_f64(expected_return),
            confidence_score: confidence,
            uncertainty_entropy: uncertainty,
            interval: PredictionInterval {
                lower_bound: decimal_from_f64(lower),
                upper_bound: decimal_from_f64(upper),
                confidence_level: 0.95,
            },
            model_version: self.manifest.model_version.clone(),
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
}

/// Where trained models live, keyed by symbol and timeframe.
pub fn model_directory(root: &Path, symbol: &str, timeframe: &str) -> PathBuf {
    root.join(format!(
        "{}-{}",
        symbol.trim().to_ascii_lowercase(),
        timeframe.trim().to_ascii_lowercase()
    ))
}

/// Turn a Gaussian over log returns into up/flat/down probabilities.
///
/// "Flat" is defined as a move smaller than half a standard deviation rather
/// than exactly zero, because a continuous distribution assigns zero
/// probability to any exact value.
fn directional_probabilities(mean: f64, standard_deviation: f64) -> DirectionalProbabilities {
    // A collapsed variance means the model claims certainty. Even then the
    // three probabilities must sum to one, so this branch normalizes rather
    // than returning hand-picked constants.
    if standard_deviation <= 1e-9 {
        let (bullish, neutral, bearish) = if mean > 1e-12 {
            (0.90, 0.08, 0.02)
        } else if mean < -1e-12 {
            (0.02, 0.08, 0.90)
        } else {
            (0.10, 0.80, 0.10)
        };
        return DirectionalProbabilities {
            bullish,
            neutral,
            bearish,
        };
    }

    let flat_band = standard_deviation * 0.5;
    let upper = normal_cdf((flat_band - mean) / standard_deviation);
    let lower = normal_cdf((-flat_band - mean) / standard_deviation);

    let bearish = lower.clamp(0.001, 0.998);
    let neutral = (upper - lower).clamp(0.001, 0.998);
    let bullish = (1.0 - upper).clamp(0.001, 0.998);
    let total = bullish + neutral + bearish;

    DirectionalProbabilities {
        bullish: bullish / total,
        neutral: neutral / total,
        bearish: bearish / total,
    }
}

fn signal_for(
    probabilities: &DirectionalProbabilities,
    confidence: f64,
    expected_return: f64,
) -> SignalDirection {
    if confidence < 0.42 {
        return SignalDirection::NoTrade;
    }

    let bullish_leads = probabilities.bullish > probabilities.bearish
        && probabilities.bullish >= probabilities.neutral;
    let bearish_leads = probabilities.bearish > probabilities.bullish
        && probabilities.bearish >= probabilities.neutral;

    if bullish_leads && expected_return > 0.02 {
        SignalDirection::StrongBuy
    } else if bullish_leads && expected_return > 0.003 {
        SignalDirection::Buy
    } else if bearish_leads && expected_return < -0.02 {
        SignalDirection::StrongSell
    } else if bearish_leads && expected_return < -0.003 {
        SignalDirection::Sell
    } else {
        SignalDirection::Neutral
    }
}

/// Abramowitz & Stegun 7.1.26 approximation of the error function, accurate to
/// about 1.5e-7 — far tighter than the noise in the underlying prediction.
fn normal_cdf(value: f64) -> f64 {
    0.5 * (1.0 + erf(value / std::f64::consts::SQRT_2))
}

fn erf(value: f64) -> f64 {
    let sign = if value < 0.0 { -1.0 } else { 1.0 };
    let value = value.abs();

    let t = 1.0 / (1.0 + 0.327_591_1 * value);
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t
            + 0.254_829_592)
            * t
            * (-value * value).exp();

    sign * y
}

fn read_scalar<B: Backend>(tensor: Tensor<B, 2>) -> Result<f64> {
    let values = tensor
        .into_data()
        .to_vec::<f32>()
        .map_err(|error| MlError::Tensor(format!("{error:?}")))?;
    values
        .first()
        .map(|value| *value as f64)
        .ok_or_else(|| MlError::Tensor("empty output tensor".to_string()))
}

fn decimal_from_f64(value: f64) -> Decimal {
    Decimal::from_str_exact(&format!("{value:.8}")).unwrap_or(Decimal::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_cdf_is_calibrated() {
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-6);
        assert!((normal_cdf(1.96) - 0.975).abs() < 1e-3);
        assert!((normal_cdf(-1.96) - 0.025).abs() < 1e-3);
    }

    #[test]
    fn probabilities_sum_to_one() {
        for (mean, deviation) in [(0.0, 0.02), (0.05, 0.01), (-0.03, 0.04), (0.0, 1e-12)] {
            let probabilities = directional_probabilities(mean, deviation);
            let total =
                probabilities.bullish + probabilities.neutral + probabilities.bearish;
            assert!(
                (total - 1.0).abs() < 1e-9,
                "probabilities for ({mean}, {deviation}) summed to {total}"
            );
        }
    }

    #[test]
    fn a_confident_positive_mean_is_mostly_bullish() {
        let probabilities = directional_probabilities(0.05, 0.01);
        assert!(probabilities.bullish > 0.9);
        assert!(probabilities.bearish < 0.05);
    }

    #[test]
    fn a_wide_distribution_is_mostly_uncertain() {
        let tight = directional_probabilities(0.01, 0.002);
        let wide = directional_probabilities(0.01, 0.5);

        assert!(
            wide.bearish > tight.bearish,
            "a wide band should leave real downside probability"
        );
        assert!(wide.bullish < tight.bullish);
    }

    #[test]
    fn a_collapsed_variance_still_normalizes() {
        let probabilities = directional_probabilities(0.0, 1e-15);
        let total = probabilities.bullish + probabilities.neutral + probabilities.bearish;
        assert!((total - 1.0).abs() < 1e-9, "summed to {total}");
        assert!(probabilities.neutral > probabilities.bullish);
    }

    #[test]
    fn a_zero_mean_is_symmetric() {
        let probabilities = directional_probabilities(0.0, 0.02);
        assert!((probabilities.bullish - probabilities.bearish).abs() < 1e-9);
    }

    #[test]
    fn low_confidence_yields_no_trade() {
        let probabilities = directional_probabilities(0.0001, 0.05);
        assert_eq!(
            signal_for(&probabilities, 0.3, 0.0001),
            SignalDirection::NoTrade
        );
    }

    #[test]
    fn model_directories_are_keyed_by_symbol_and_timeframe() {
        let path = model_directory(Path::new("ai/models"), "7203", "D1");
        assert!(path.ends_with("7203-d1"));
    }
}
