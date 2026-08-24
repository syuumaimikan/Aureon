use crate::state::AppState;
use axum::{extract::State, Json};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::sync::Arc;

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub environment: &'static str,
    pub database_connected: bool,
    pub market_data_provider: &'static str,
    pub paper_trading_enabled: bool,
    pub auto_sync_enabled: bool,
    pub auth_enabled: bool,
    pub trading_mode: &'static str,
    pub live_trading_enabled: bool,
    pub server_time: DateTime<Utc>,
    pub uptime_seconds: i64,
}

pub async fn health_check(State(state): State<Arc<AppState>>) -> Json<HealthResponse> {
    let now = Utc::now();
    let uptime = (now - state.start_time).num_seconds();

    Json(HealthResponse {
        status: "healthy",
        name: state.app_name,
        version: state.version,
        environment: state.environment.as_str(),
        database_connected: state.database_pool.is_some(),
        market_data_provider: state.market_data.provider_name(),
        paper_trading_enabled: state.paper_trading_enabled,
        auto_sync_enabled: state.auto_sync_enabled,
        auth_enabled: state.api_key.is_some(),
        trading_mode: state.trading_mode.as_str(),
        live_trading_enabled: state.live_trading_enabled,
        server_time: now,
        uptime_seconds: uptime,
    })
}
