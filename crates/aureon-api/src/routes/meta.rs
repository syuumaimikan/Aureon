use crate::{error::ApiError, state::AppState};
use aureon_core::{
    AppEnvironment, AssetClass, TradingMode, SUPPORTED_ASSET_CLASSES, SUPPORTED_LANGUAGES,
};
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
    pub trading_mode: TradingMode,
    pub live_trading_enabled: bool,
    pub news_live: bool,
    pub symbol_search_enabled: bool,
    /// True when this binary also serves the web UI.
    pub embedded_ui: bool,
    pub stream_interval_seconds: u64,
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
        trading_mode: state.trading_mode,
        live_trading_enabled: state.live_trading_enabled,
        news_live: state.news_live,
        symbol_search_enabled: state.symbol_search.is_some(),
        embedded_ui: crate::ui::is_embedded(),
        stream_interval_seconds: state.stream_interval_seconds,
        supported_asset_classes: SUPPORTED_ASSET_CLASSES.to_vec(),
        supported_languages: SUPPORTED_LANGUAGES.to_vec(),
    }))
}
