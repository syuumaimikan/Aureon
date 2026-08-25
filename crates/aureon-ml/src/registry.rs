//! Discovering and caching trained models at runtime.
//!
//! Models are per symbol *and* timeframe, because a network fitted on daily
//! Toyota bars has learned nothing transferable about 5-minute Bitcoin. The
//! registry loads them lazily on first use and keeps them in memory
//! afterwards; loading is a filesystem read plus a tensor deserialization, far
//! too slow to repeat on every chart refresh.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

use aureon_core::{AiPrediction, Candle, InstrumentId};

use crate::{
    error::{MlError, Result},
    infer::{model_directory, TrainedModel},
    train::ModelManifest,
    InferenceBackend,
};

/// The model key clients pass to select the custom network.
pub const CUSTOM_MODEL_KEY: &str = "aureon-net";

/// Lazily-loaded collection of trained models.
#[derive(Clone)]
pub struct CustomModelRegistry {
    root: PathBuf,
    loaded: Arc<RwLock<HashMap<String, Arc<TrainedModel<InferenceBackend>>>>>,
}

impl CustomModelRegistry {
    /// `root` is the directory training writes into, typically `ai/models`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            loaded: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Manifests for every model on disk, newest training first.
    ///
    /// A directory that fails to parse is skipped rather than failing the
    /// whole listing: one corrupt model must not hide the working ones.
    pub fn available_models(&self) -> Vec<ModelManifest> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };

        let mut manifests: Vec<ModelManifest> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| {
                let manifest = std::fs::read_to_string(entry.path().join("manifest.json")).ok()?;
                serde_json::from_str::<ModelManifest>(&manifest).ok()
            })
            .collect();

        manifests.sort_by_key(|manifest| std::cmp::Reverse(manifest.trained_at));
        manifests
    }

    /// True when a model exists for this symbol and timeframe.
    pub fn has_model(&self, symbol: &str, timeframe: &str) -> bool {
        model_directory(&self.root, symbol, timeframe)
            .join("manifest.json")
            .exists()
    }

    /// Load (or return the cached) model for a symbol and timeframe.
    pub fn get(
        &self,
        symbol: &str,
        timeframe: &str,
    ) -> Result<Arc<TrainedModel<InferenceBackend>>> {
        let key = cache_key(symbol, timeframe);

        if let Ok(cache) = self.loaded.read() {
            if let Some(model) = cache.get(&key) {
                return Ok(model.clone());
            }
        }

        let directory = model_directory(&self.root, symbol, timeframe);
        if !directory.join("manifest.json").exists() {
            return Err(MlError::ModelNotFound(format!(
                "{symbol} {timeframe} (looked in {})",
                directory.display()
            )));
        }

        let device = Default::default();
        let model = Arc::new(TrainedModel::<InferenceBackend>::load(&directory, &device)?);

        if let Ok(mut cache) = self.loaded.write() {
            cache.insert(key, model.clone());
        }

        Ok(model)
    }

    /// Predict with the custom model for this instrument and timeframe.
    pub fn predict(
        &self,
        instrument: &InstrumentId,
        timeframe: &str,
        candles: &[Candle],
        bar_minutes: u32,
    ) -> Result<AiPrediction> {
        let model = self.get(&instrument.symbol, timeframe)?;
        let device = Default::default();
        model.predict(instrument, candles, bar_minutes, &device)
    }

    /// Drop cached models so a freshly trained one is picked up without a
    /// restart.
    pub fn invalidate(&self) {
        if let Ok(mut cache) = self.loaded.write() {
            cache.clear();
        }
    }
}

fn cache_key(symbol: &str, timeframe: &str) -> String {
    format!(
        "{}|{}",
        symbol.trim().to_ascii_uppercase(),
        timeframe.trim().to_ascii_lowercase()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_no_model_for_an_empty_root() {
        let registry = CustomModelRegistry::new("does/not/exist");
        assert!(registry.available_models().is_empty());
        assert!(!registry.has_model("AAPL", "d1"));
    }

    #[test]
    fn missing_models_produce_a_clear_error() {
        let registry = CustomModelRegistry::new("does/not/exist");
        let error = registry
            .get("AAPL", "d1")
            .expect_err("should not find a model");
        assert!(matches!(error, MlError::ModelNotFound(_)));
    }

    #[test]
    fn cache_keys_normalize_case() {
        assert_eq!(cache_key("aapl", "D1"), cache_key("AAPL", "d1"));
    }
}
