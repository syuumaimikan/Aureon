use std::sync::Arc;

use aureon_core::{AssetClass, Timeframe};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    error::ApiError,
    services::{
        build_instrument, historical_request, load_candles, load_recent_analysis_runs,
        record_analysis_run,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct SignalRequest {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub exchange: Option<String>,
    pub limit: Option<usize>,
    pub horizon_minutes: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct SignalResponse {
    pub source: String,
    pub candle_count: usize,
    pub decision: aureon_portfolio::SignalDecision,
    pub comparison: aureon_prediction::PredictionComparison,
}

#[derive(Debug, Deserialize)]
pub struct AnalysisHistoryQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct AnalysisHistoryResponse {
    pub count: usize,
    pub runs: Vec<aureon_data::AnalysisRunRecord>,
}

pub async fn generate_signal(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SignalRequest>,
) -> Result<Json<SignalResponse>, ApiError> {
    let (instrument, timeframe, source, candles, decision, _, response) =
        build_signal_response(&state, &payload).await?;

    record_analysis_run(
        &state,
        aureon_data::AnalysisRunRecord {
            id: Uuid::new_v4(),
            instrument,
            timeframe: timeframe.to_string(),
            horizon_minutes: payload.horizon_minutes.unwrap_or(60) as i32,
            candle_count: candles.len() as i32,
            source,
            decision,
            created_at: chrono::Utc::now(),
        },
    )
    .await?;

    Ok(Json(response))
}

pub async fn preview_signal(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SignalRequest>,
) -> Result<Json<SignalResponse>, ApiError> {
    let (_, _, _, _, _, _, response) = build_signal_response(&state, &query).await?;
    Ok(Json(response))
}

async fn build_signal_response(
    state: &Arc<AppState>,
    payload: &SignalRequest,
) -> Result<
    (
        aureon_core::InstrumentId,
        Timeframe,
        String,
        Vec<aureon_core::Candle>,
        aureon_portfolio::SignalDecision,
        aureon_prediction::PredictionComparison,
        SignalResponse,
    ),
    ApiError,
> {
    let asset_class = payload
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = payload
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;
    let instrument = build_instrument(&payload.symbol, asset_class, payload.exchange.as_deref())?;
    let request = historical_request(instrument.clone(), timeframe, payload.limit.unwrap_or(64))?;
    let (source, candles) = load_candles(state, request).await?;
    let ensemble = aureon_portfolio::PortfolioEngine::analyze_with_comparison(
        instrument.clone(),
        candles.clone(),
        payload.horizon_minutes.unwrap_or(60),
    );
    let decision = ensemble.decision.clone();
    let comparison = ensemble.comparison.clone();

    let response = SignalResponse {
        source: source.clone(),
        candle_count: candles.len(),
        decision: decision.clone(),
        comparison: comparison.clone(),
    };

    Ok((
        instrument, timeframe, source, candles, decision, comparison, response,
    ))
}

pub async fn get_signal_history(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AnalysisHistoryQuery>,
) -> Result<Json<AnalysisHistoryResponse>, ApiError> {
    let runs = load_recent_analysis_runs(&state, query.limit.unwrap_or(20)).await?;
    Ok(Json(AnalysisHistoryResponse {
        count: runs.len(),
        runs,
    }))
}
