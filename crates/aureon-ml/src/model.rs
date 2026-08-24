//! The custom Aureon network, built on Burn.
//!
//! The network predicts a **distribution**, not a number: two heads produce a
//! mean log-return and a log-variance, trained with Gaussian negative
//! log-likelihood. That is the right shape for this project — Aureon's entire
//! output contract is probabilistic, so a model that only emits a point
//! estimate would need its uncertainty invented afterwards.
//!
//! The heteroscedastic term also makes the model honest about regime changes
//! on its own: it can widen its own error band on bars that look unpredictable
//! instead of being uniformly confident.

use burn::{
    config::Config,
    module::Module,
    nn::{Dropout, DropoutConfig, Linear, LinearConfig, Relu},
    tensor::{backend::Backend, ElementConversion, Tensor},
};

use crate::features::FEATURE_DIM;

/// Bounds on the predicted log-variance.
///
/// Unbounded, the variance head can drive the NLL down by predicting enormous
/// uncertainty on hard samples and effectively ignoring them. `exp(-12)` and
/// `exp(1)` bracket every plausible per-horizon return variance.
const MIN_LOG_VARIANCE: f64 = -12.0;
const MAX_LOG_VARIANCE: f64 = 1.0;

#[derive(Config, Debug)]
pub struct ForecastNetConfig {
    #[config(default = 30)]
    pub input_dim: usize,
    #[config(default = 96)]
    pub hidden_dim: usize,
    #[config(default = 48)]
    pub second_hidden_dim: usize,
    #[config(default = 0.15)]
    pub dropout: f64,
}

impl ForecastNetConfig {
    /// Config matching the feature pipeline's width.
    pub fn for_features() -> Self {
        Self::new().with_input_dim(FEATURE_DIM)
    }

    pub fn init<B: Backend>(&self, device: &B::Device) -> ForecastNet<B> {
        ForecastNet {
            input: LinearConfig::new(self.input_dim, self.hidden_dim).init(device),
            hidden: LinearConfig::new(self.hidden_dim, self.second_hidden_dim).init(device),
            mean_head: LinearConfig::new(self.second_hidden_dim, 1).init(device),
            log_variance_head: LinearConfig::new(self.second_hidden_dim, 1).init(device),
            activation: Relu::new(),
            dropout: DropoutConfig::new(self.dropout).init(),
        }
    }
}

#[derive(Module, Debug)]
pub struct ForecastNet<B: Backend> {
    input: Linear<B>,
    hidden: Linear<B>,
    mean_head: Linear<B>,
    log_variance_head: Linear<B>,
    activation: Relu,
    dropout: Dropout,
}

/// What the network predicts for a batch: a mean and a log-variance per row.
pub struct DistributionOutput<B: Backend> {
    pub mean: Tensor<B, 2>,
    pub log_variance: Tensor<B, 2>,
}

impl<B: Backend> ForecastNet<B> {
    /// `features` is `[batch, input_dim]`.
    pub fn forward(&self, features: Tensor<B, 2>) -> DistributionOutput<B> {
        let hidden = self.activation.forward(self.input.forward(features));
        let hidden = self.dropout.forward(hidden);
        let hidden = self.activation.forward(self.hidden.forward(hidden));

        DistributionOutput {
            mean: self.mean_head.forward(hidden.clone()),
            log_variance: self
                .log_variance_head
                .forward(hidden)
                .clamp(MIN_LOG_VARIANCE, MAX_LOG_VARIANCE),
        }
    }

    /// Gaussian negative log-likelihood, averaged over the batch.
    ///
    /// `0.5 * (log_var + (y - mu)^2 / exp(log_var))`, dropping the constant
    /// `log(2*pi)` term since it does not affect the gradient.
    pub fn loss(&self, features: Tensor<B, 2>, targets: Tensor<B, 2>) -> Tensor<B, 1> {
        let output = self.forward(features);
        let squared_error = (targets - output.mean.clone()).powf_scalar(2.0);
        let precision = output.log_variance.clone().neg().exp();

        (output.log_variance + squared_error * precision)
            .mul_scalar(0.5)
            .mean()
    }

    /// Mean squared error, for reporting in units a human can read.
    pub fn mean_squared_error(&self, features: Tensor<B, 2>, targets: Tensor<B, 2>) -> f64 {
        let output = self.forward(features);
        let error = (targets - output.mean).powf_scalar(2.0).mean();
        error.into_scalar().elem::<f64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use burn::backend::NdArray;
    use burn::tensor::TensorData;

    type TestBackend = NdArray<f32>;

    fn batch(rows: usize) -> Tensor<TestBackend, 2> {
        let device = Default::default();
        let values: Vec<f32> = (0..rows * FEATURE_DIM)
            .map(|index| (index % 7) as f32 * 0.1 - 0.3)
            .collect();
        Tensor::from_data(
            TensorData::new(values, [rows, FEATURE_DIM]),
            &device,
        )
    }

    #[test]
    fn forward_produces_one_prediction_per_row() {
        let device = Default::default();
        let model = ForecastNetConfig::for_features().init::<TestBackend>(&device);
        let output = model.forward(batch(5));

        assert_eq!(output.mean.dims(), [5, 1]);
        assert_eq!(output.log_variance.dims(), [5, 1]);
    }

    #[test]
    fn log_variance_stays_inside_its_bounds() {
        let device = Default::default();
        let model = ForecastNetConfig::for_features().init::<TestBackend>(&device);
        let output = model.forward(batch(16));

        let values: Vec<f32> = output
            .log_variance
            .into_data()
            .to_vec()
            .expect("log variance should read back");
        for value in values {
            assert!(
                (value as f64) >= MIN_LOG_VARIANCE - 1e-4
                    && (value as f64) <= MAX_LOG_VARIANCE + 1e-4,
                "log variance {value} escaped its clamp"
            );
        }
    }

    #[test]
    fn loss_is_finite_and_scalar() {
        let device = Default::default();
        let model = ForecastNetConfig::for_features().init::<TestBackend>(&device);
        let targets = Tensor::<TestBackend, 2>::from_data(
            TensorData::new(vec![0.01f32; 5], [5, 1]),
            &device,
        );

        let loss = model.loss(batch(5), targets).into_scalar().elem::<f64>();
        assert!(loss.is_finite(), "loss was {loss}");
    }

    #[test]
    fn config_matches_the_feature_pipeline_width() {
        assert_eq!(ForecastNetConfig::for_features().input_dim, FEATURE_DIM);
    }
}
