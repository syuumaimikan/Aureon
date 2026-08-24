//! Aureon's own trained models.
//!
//! Everything in this crate exists so a user can pick "Aureon's own AI"
//! instead of the built-in heuristic models and get a network that was
//! actually fitted on real price history — trained with [Burn], on real
//! candles fetched from the configured market data provider.
//!
//! The pipeline is deliberately split so the parts most likely to hide a bug
//! are the parts that are pure and easy to test:
//!
//! | module | responsibility |
//! |---|---|
//! | [`features`] | candles into leak-free feature vectors |
//! | [`dataset`] | chronological splits and train-only scaling |
//! | [`model`] | the Burn network: mean and variance heads |
//! | [`train`] | Adam with early stopping, plus honest skill metrics |
//! | [`recipe`] | reproducible batch training runs |
//! | [`pipeline`] | fetch, build, train, and package in one flow |
//! | [`infer`] | a trained model into an [`aureon_core::AiPrediction`] |
//!
//! [Burn]: https://burn.dev

pub mod dataset;
pub mod error;
pub mod features;
pub mod infer;
pub mod model;
pub mod pipeline;
pub mod recipe;
pub mod registry;
pub mod train;

pub use dataset::{build_dataset, Dataset, FeatureScaler};
pub use error::{MlError, Result};
pub use features::{
    build_samples, feature_names, latest_feature_vector, Sample, FEATURE_DIM, MIN_HISTORY,
};
pub use infer::{model_directory, TrainedModel};
pub use model::{ForecastNet, ForecastNetConfig};
pub use recipe::{
    summarize, RecipeInstrument, RecipeOutcome, RecipeReport, RecipeSummary, TrainingRecipe,
};
pub use registry::{CustomModelRegistry, CUSTOM_MODEL_KEY};
pub use train::{save, train, ModelManifest, TrainingConfig, TrainingReport};

/// CPU backend used for inference. Training uses the autodiff wrapper.
pub type InferenceBackend = burn::backend::NdArray<f32>;

/// Backend used for training.
pub type TrainingBackend = burn::backend::Autodiff<InferenceBackend>;

pub fn ml_subsystem_ready() -> bool {
    true
}
