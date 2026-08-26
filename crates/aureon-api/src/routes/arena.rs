//! The arena: every model trading the same tape, ranked by what it ends with.
//!
//! Read-only and stateless. A contest is recomputed from the tape on every
//! request rather than stored, because storing a leaderboard invites reading
//! it later as a claim about the future, which it is not -- it is a statement
//! about one instrument over one stretch of history.

use std::sync::Arc;

use aureon_backtest::arena::{self, ArenaResult};
use aureon_core::{AssetClass, Timeframe};
use axum::{
    extract::{Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{build_instrument, historical_request, load_candles},
    state::AppState,
};

/// The stake every contestant starts from when the caller does not say.
///
/// Matches the demo account, so a contest reads against the same mental
/// anchor the rest of the app uses.
const DEFAULT_STAKE: f64 = 1_000_000.0;

/// The most tape one contest may pull.
///
/// Each contestant re-runs the whole tape, so cost grows with the field, and
/// an unbounded `limit` lets one request occupy a worker for a long time.
const MAX_CANDLES: usize = 1_000;

#[derive(Debug, Deserialize)]
pub struct ArenaRequest {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub exchange: Option<String>,
    pub limit: Option<usize>,
    pub horizon_minutes: Option<u32>,
    pub starting_capital: Option<f64>,
    /// Optional period. Both bounds inclusive; omitted means the whole tape.
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct ArenaResponse {
    pub source: String,
    pub symbol: String,
    /// The result carries the period actually covered, which is not
    /// necessarily the period asked for.
    #[serde(flatten)]
    pub contest: ArenaResult,
}

pub async fn run_arena(
    State(state): State<Arc<AppState>>,
    Query(request): Query<ArenaRequest>,
) -> Result<Json<ArenaResponse>, ApiError> {
    let asset_class = request
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = request
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;
    let instrument = build_instrument(&request.symbol, asset_class, request.exchange.as_deref())?;

    if let (Some(from), Some(to)) = (request.from, request.to) {
        if from >= to {
            return Err(ApiError::BadRequest(
                "the period must start before it ends".to_string(),
            ));
        }
    }

    let limit = request
        .limit
        .unwrap_or(256)
        .clamp(arena::MIN_CANDLES, MAX_CANDLES);
    let horizon_minutes = request.horizon_minutes.unwrap_or(60);
    let stake = request.starting_capital.unwrap_or(DEFAULT_STAKE);

    let historical = historical_request(instrument.clone(), timeframe, limit)?;
    let (source, candles) = load_candles(&state, historical).await?;

    let candles = match (request.from, request.to) {
        (None, None) => candles,
        (from, to) => arena::slice_period(
            &candles,
            from.unwrap_or(DateTime::<Utc>::MIN_UTC),
            to.unwrap_or(DateTime::<Utc>::MAX_UTC),
        ),
    };

    // Five models each re-run the whole tape. That is real CPU work, and doing
    // it on an async worker stalls every other request on this thread.
    let contest = tokio::task::spawn_blocking(move || {
        arena::run(
            instrument,
            &candles,
            horizon_minutes,
            stake,
            Default::default(),
        )
    })
    .await
    .map_err(|error| ApiError::InternalMessage(format!("the contest did not finish: {error}")))?
    .map_err(ApiError::BadRequest)?;

    Ok(Json(ArenaResponse {
        source,
        symbol: request.symbol,
        contest,
    }))
}
