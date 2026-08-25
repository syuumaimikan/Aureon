use std::sync::Arc;

use aureon_core::{AssetClass, Timeframe};
use aureon_paper_trading::{PaperAccount, PaperTradingEngine, DEFAULT_INITIAL_CASH};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::OptionalAccount,
    error::ApiError,
    security::{ensure_paper_trading_enabled, require_api_key},
    services::{
        build_instrument, demo_book_for, historical_request, load_candles, load_paper_account,
        load_recent_paper_trade_runs, record_paper_trade_run, refresh_paper_account_marks,
        save_paper_account,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ExecuteSignalRequest {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub exchange: Option<String>,
    pub limit: Option<usize>,
    pub horizon_minutes: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct PaperTradingResponse {
    pub source: String,
    pub candle_count: usize,
    pub account: PaperAccount,
    pub decision: aureon_portfolio::SignalDecision,
}

#[derive(Debug, Deserialize)]
pub struct ResetPaperAccountRequest {
    pub initial_cash: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct ResetPaperAccountResponse {
    pub status: &'static str,
    pub account: PaperAccount,
}

#[derive(Debug, Deserialize)]
pub struct PaperTradeHistoryQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct PaperTradeHistoryResponse {
    pub count: usize,
    pub runs: Vec<aureon_data::PaperTradeRunRecord>,
}

pub async fn get_state(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
) -> Result<Json<PaperAccount>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    let account = refresh_paper_account_marks(&state, &demo_book_for(&state, &caller)).await?;
    Ok(Json(account))
}

pub async fn execute_signal(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    headers: HeaderMap,
    Json(payload): Json<ExecuteSignalRequest>,
) -> Result<Json<PaperTradingResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    require_api_key(&headers, &state)?;
    let book = demo_book_for(&state, &caller);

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
    let (source, candles) = load_candles(&state, request).await?;

    let mut account = load_paper_account(&state, &book).await?;
    let decision = PaperTradingEngine::evaluate_signal(
        &mut account,
        instrument.clone(),
        candles.clone(),
        payload.horizon_minutes.unwrap_or(60),
        state.trading_mode,
    );
    save_paper_account(&state, &book, &account).await?;

    record_paper_trade_run(
        &state,
        aureon_data::PaperTradeRunRecord {
            id: Uuid::new_v4(),
            account_id: book.clone(),
            instrument,
            timeframe: timeframe.to_string(),
            horizon_minutes: payload.horizon_minutes.unwrap_or(60) as i32,
            candle_count: candles.len() as i32,
            source: source.clone(),
            decision: decision.clone(),
            account_snapshot: account.clone(),
            created_at: chrono::Utc::now(),
        },
    )
    .await?;

    Ok(Json(PaperTradingResponse {
        source,
        candle_count: candles.len(),
        account,
        decision,
    }))
}

pub async fn get_history(
    State(state): State<Arc<AppState>>,
    Query(query): Query<PaperTradeHistoryQuery>,
) -> Result<Json<PaperTradeHistoryResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    let runs = load_recent_paper_trade_runs(&state, query.limit.unwrap_or(20)).await?;
    Ok(Json(PaperTradeHistoryResponse {
        count: runs.len(),
        runs,
    }))
}

pub async fn reset_state(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    headers: HeaderMap,
    Json(payload): Json<ResetPaperAccountRequest>,
) -> Result<Json<ResetPaperAccountResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    require_api_key(&headers, &state)?;
    let book = demo_book_for(&state, &caller);

    // The constant, not a second copy of the number: a reset that produced
    // a different starting balance from a fresh account would make every
    // return figure incomparable between the two.
    let initial_cash = payload.initial_cash.unwrap_or(DEFAULT_INITIAL_CASH);
    if initial_cash <= 0.0 {
        return Err(ApiError::BadRequest(
            "initial_cash must be greater than zero".to_string(),
        ));
    }

    let account = PaperAccount::new(initial_cash);
    save_paper_account(&state, &book, &account).await?;

    Ok(Json(ResetPaperAccountResponse {
        status: "reset",
        account,
    }))
}
