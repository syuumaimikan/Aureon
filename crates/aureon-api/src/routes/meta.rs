use crate::{error::ApiError, state::AppState};
use aureon_core::{AppEnvironment, AssetClass, SUPPORTED_ASSET_CLASSES, SUPPORTED_LANGUAGES};
use axum::{extract::State, Json};
use serde::Serialize;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct MetaResponse {
    pub name: &'static str,
    pub version: &'static str,
    pub environment: AppEnvironment,
    pub database_connected: bool,
    pub market_data_provider: &'static str,
    pub paper_trading_enabled: bool,
    pub auto_sync_enabled: bool,
    pub auth_enabled: bool,
    pub supported_asset_classes: Vec<AssetClass>,
    pub supported_languages: Vec<&'static str>,
}

pub async fn get_meta(State(state): State<Arc<AppState>>) -> Result<Json<MetaResponse>, ApiError> {
    if state.version.is_empty() {
        return Err(ApiError::Internal("application version is unavailable"));
    }

    Ok(Json(MetaResponse {
        name: state.app_name,
        version: state.version,
        environment: state.environment,
        database_connected: state.database_pool.is_some(),
        market_data_provider: state.market_data.provider_name(),
        paper_trading_enabled: state.paper_trading_enabled,
        auto_sync_enabled: state.auto_sync_enabled,
        auth_enabled: state.api_key.is_some(),
        supported_asset_classes: SUPPORTED_ASSET_CLASSES.to_vec(),
        supported_languages: SUPPORTED_LANGUAGES.to_vec(),
    }))
}
