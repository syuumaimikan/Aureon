//! What the model picker offers.
//!
//! Two families: the built-in heuristic models, which are always available,
//! and the networks the user trained themselves, which exist only for the
//! symbol and timeframe they were fitted on. The endpoint reports each trained
//! model's out-of-sample skill so the picker can show whether it is actually
//! worth selecting rather than presenting every model as equally good.

use std::sync::Arc;

use aureon_ml::{train::TrainingReport, CUSTOM_MODEL_KEY};
use aureon_prediction::PredictionModelKey;
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct BuiltInModel {
    pub key: String,
    pub display_name: &'static str,
    pub family: &'static str,
    pub description_en: &'static str,
    pub description_ja: &'static str,
}

#[derive(Debug, Serialize)]
pub struct CustomModel {
    pub key: &'static str,
    pub model_version: String,
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub horizon_bars: usize,
    pub trained_at: chrono::DateTime<chrono::Utc>,
    pub candles_used: usize,
    /// Out-of-sample skill against predicting the training mean. Negative
    /// means the model is worse than that baseline.
    pub skill_score: f64,
    pub directional_accuracy: f64,
    pub report: TrainingReport,
    /// True when the model beat its baseline out of sample.
    pub beats_baseline: bool,
}

#[derive(Debug, Serialize)]
pub struct ModelsResponse {
    pub built_in: Vec<BuiltInModel>,
    pub custom: Vec<CustomModel>,
    pub custom_model_key: &'static str,
    pub model_root: String,
    /// Command that trains a model for the requested symbol.
    pub train_command: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ModelsQuery {
    /// When given, the response includes a ready-to-run training command.
    pub symbol: Option<String>,
    pub timeframe: Option<String>,
}

pub async fn list_models(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ModelsQuery>,
) -> Json<ModelsResponse> {
    let built_in = PredictionModelKey::all()
        .into_iter()
        .map(|key| BuiltInModel {
            key: key.to_string(),
            display_name: key.display_name(),
            family: "built-in",
            description_en: describe_en(key),
            description_ja: describe_ja(key),
        })
        .collect();

    let custom = state
        .custom_models
        .available_models()
        .into_iter()
        .map(|manifest| CustomModel {
            key: CUSTOM_MODEL_KEY,
            model_version: manifest.model_version,
            symbol: manifest.symbol,
            asset_class: manifest.asset_class,
            timeframe: manifest.timeframe,
            horizon_bars: manifest.horizon,
            trained_at: manifest.trained_at,
            candles_used: manifest.candles_used,
            skill_score: manifest.report.skill_score,
            directional_accuracy: manifest.report.directional_accuracy,
            beats_baseline: manifest.report.skill_score > 0.0,
            report: manifest.report,
        })
        .collect();

    let train_command = query.symbol.as_deref().map(|symbol| {
        let timeframe = query.timeframe.as_deref().unwrap_or("d1");
        format!(
            "cargo run -p aureon-ml --bin aureon-train -- --symbol {symbol} --timeframe {timeframe} --bars 700"
        )
    });

    Json(ModelsResponse {
        built_in,
        custom,
        custom_model_key: CUSTOM_MODEL_KEY,
        model_root: state.custom_models.root().display().to_string(),
        train_command,
    })
}

fn describe_en(key: PredictionModelKey) -> &'static str {
    match key {
        PredictionModelKey::Ensemble => {
            "Blends all built-in models, weighted by the current market regime."
        }
        PredictionModelKey::Baseline => {
            "Balanced read of momentum, volume, and regime. A sensible default."
        }
        PredictionModelKey::Momentum => "Assumes recent direction continues. Strong in trends.",
        PredictionModelKey::MeanReversion => {
            "Assumes stretched prices snap back. Strong in sideways markets."
        }
        PredictionModelKey::RegimeAware => {
            "Leans on the detected market regime over raw price movement."
        }
        // Says plainly that the mean is near zero. A model described only by
        // its machinery would be picked for the machinery; this one earns its
        // place through the band, and the description has to say so or it
        // will be judged on the wrong half.
        PredictionModelKey::Statistical => {
            "An autoregressive mean with a GARCH(1,1) variance. Its direction \
             call is deliberately small — the value is the prediction \
             interval, which is measured from how much this instrument has \
             actually been moving rather than scaled from a constant."
        }
    }
}

fn describe_ja(key: PredictionModelKey) -> &'static str {
    match key {
        PredictionModelKey::Ensemble => {
            "内蔵モデルすべてを、現在の市場レジームに応じた重みで統合します。"
        }
        PredictionModelKey::Baseline => {
            "モメンタム・出来高・レジームをバランスよく評価する標準モデルです。"
        }
        PredictionModelKey::Momentum => {
            "直近の値動きが続くと想定します。トレンド相場に強いモデルです。"
        }
        PredictionModelKey::MeanReversion => {
            "行き過ぎた価格は戻ると想定します。レンジ相場に強いモデルです。"
        }
        PredictionModelKey::RegimeAware => {
            "価格変動そのものより、検出した市場レジームを重視します。"
        }
        PredictionModelKey::Statistical => {
            "自己回帰モデルとGARCH(1,1)による統計モデルです。方向性の予測は\
             意図的に控えめで、価値は予測区間にあります。区間は定数ではなく\
             実際の値動きの大きさから推定されます。"
        }
    }
}
