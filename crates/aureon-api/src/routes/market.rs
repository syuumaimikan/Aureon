use std::sync::Arc;

use aureon_core::{AssetClass, Timeframe};

use axum::{
    extract::{Query, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    security::require_api_key,
    services::{
        build_instrument, historical_request, load_candles, load_instruments, load_quote,
        load_recent_sync_jobs, record_sync_job, sync_candles_to_database, sync_market_universe,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct QuoteQuery {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CandleQuery {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub exchange: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct CandleResponse {
    pub source: String,
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub candle_count: usize,
    pub candles: Vec<aureon_core::Candle>,
}

#[derive(Debug, Serialize)]
pub struct QuoteResponse {
    pub source: String,
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub quote: aureon_core::Quote,
}

#[derive(Debug, Deserialize)]
pub struct QuotesQuery {
    pub asset_class: Option<String>,
    pub exchange: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct QuotesResponseItem {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub display_name: String,
    pub source: String,
    pub quote: aureon_core::Quote,
}

#[derive(Debug, Serialize)]
pub struct QuotesResponse {
    pub count: usize,
    pub items: Vec<QuotesResponseItem>,
}

#[derive(Debug, Serialize)]
pub struct SyncResponse {
    pub status: &'static str,
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub stored_candles: usize,
}

#[derive(Debug, Deserialize)]
pub struct BulkSyncRequest {
    pub timeframe: String,
    pub limit: Option<usize>,
    pub max_instruments: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct BulkSyncItemResponse {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub stored_candles: usize,
}

#[derive(Debug, Serialize)]
pub struct BulkSyncResponse {
    pub status: &'static str,
    pub synced_instruments: usize,
    pub items: Vec<BulkSyncItemResponse>,
}

#[derive(Debug, Deserialize)]
pub struct SyncHistoryQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct SyncHistoryResponse {
    pub count: usize,
    pub jobs: Vec<aureon_data::SyncJobRecord>,
}

pub async fn get_quote(
    State(state): State<Arc<AppState>>,
    Query(query): Query<QuoteQuery>,
) -> Result<Json<QuoteResponse>, ApiError> {
    let asset_class = query
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;
    let (source, quote) = load_quote(&state, instrument.clone()).await?;

    Ok(Json(QuoteResponse {
        source,
        symbol: instrument.symbol,
        asset_class: instrument.asset_class.to_string(),
        exchange: instrument.exchange,
        quote,
    }))
}

pub async fn get_quotes(
    State(state): State<Arc<AppState>>,
    Query(query): Query<QuotesQuery>,
) -> Result<Json<QuotesResponse>, ApiError> {
    let (source_name, instruments) = load_instruments(&state).await?;
    let requested_asset_class = query
        .asset_class
        .as_deref()
        .map(str::parse::<AssetClass>)
        .transpose()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let requested_exchange = query
        .exchange
        .as_ref()
        .map(|value| value.trim().to_ascii_uppercase());
    let limit = query.limit.unwrap_or(8).clamp(1, 20);

    let selected = instruments
        .into_iter()
        .filter(|instrument| instrument.is_active)
        .filter(|instrument| {
            requested_asset_class
                .map(|asset_class| instrument.id.asset_class == asset_class)
                .unwrap_or(true)
        })
        .filter(|instrument| {
            requested_exchange
                .as_ref()
                .map(|exchange| instrument.id.exchange.as_deref() == Some(exchange.as_str()))
                .unwrap_or(true)
        })
        .take(limit)
        .collect::<Vec<_>>();

    let mut items = Vec::new();
    for instrument in selected {
        if let Ok((source, quote)) = load_quote(&state, instrument.id.clone()).await {
            items.push(QuotesResponseItem {
                symbol: instrument.id.symbol,
                asset_class: instrument.id.asset_class.to_string(),
                exchange: instrument.id.exchange,
                display_name: instrument.display_name,
                source,
                quote,
            });
        }
    }

    if items.is_empty() {
        return Err(ApiError::ServiceUnavailable(format!(
            "no live quotes available from {}",
            source_name
        )));
    }

    Ok(Json(QuotesResponse {
        count: items.len(),
        items,
    }))
}

pub async fn get_candles(
    State(state): State<Arc<AppState>>,
    Query(query): Query<CandleQuery>,
) -> Result<Json<CandleResponse>, ApiError> {
    let asset_class = query
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = query
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;
    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;
    let request = historical_request(instrument.clone(), timeframe, query.limit.unwrap_or(50))?;
    let (source, candles) = load_candles(&state, request).await?;

    Ok(Json(CandleResponse {
        source,
        symbol: instrument.symbol,
        asset_class: instrument.asset_class.to_string(),
        timeframe: timeframe.to_string(),
        candle_count: candles.len(),
        candles,
    }))
}

pub async fn sync_candles(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<CandleQuery>,
) -> Result<Json<SyncResponse>, ApiError> {
    require_api_key(&headers, &state)?;

    let asset_class = query
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = query
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;
    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;
    let request = historical_request(instrument.clone(), timeframe, query.limit.unwrap_or(100))?;

    let response = state
        .market_data
        .fetch_historical_bars(request)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;

    let stored_candles = response.candles.len();
    sync_candles_to_database(&state, instrument.clone(), timeframe, response.candles).await?;
    let _ = record_sync_job(
        &state,
        aureon_data::SyncJobRecord {
            id: uuid::Uuid::new_v4(),
            job_type: "single_sync".to_string(),
            status: "completed".to_string(),
            timeframe: timeframe.to_string(),
            requested_limit: query.limit.unwrap_or(100) as i32,
            requested_instruments: 1,
            synced_instruments: 1,
            details: vec![aureon_data::SyncJobItem {
                symbol: instrument.symbol.clone(),
                asset_class: instrument.asset_class.to_string(),
                stored_candles,
            }],
            error_message: None,
            started_at: chrono::Utc::now(),
            completed_at: Some(chrono::Utc::now()),
        },
    )
    .await;

    Ok(Json(SyncResponse {
        status: "synced",
        symbol: instrument.symbol,
        asset_class: instrument.asset_class.to_string(),
        timeframe: timeframe.to_string(),
        stored_candles,
    }))
}

pub async fn bulk_sync_candles(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<BulkSyncRequest>,
) -> Result<Json<BulkSyncResponse>, ApiError> {
    require_api_key(&headers, &state)?;

    let timeframe = payload
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;
    let limit = payload.limit.unwrap_or(200);
    if !(1..=500).contains(&limit) {
        return Err(ApiError::BadRequest(
            "limit must be between 1 and 500".to_string(),
        ));
    }

    let max_instruments = payload.max_instruments.unwrap_or(5).min(20);
    let synced =
        sync_market_universe(&state, timeframe, limit, max_instruments, "bulk_sync").await?;
    let items = synced
        .into_iter()
        .map(|(market_instrument, stored_candles)| BulkSyncItemResponse {
            symbol: market_instrument.id.symbol,
            asset_class: market_instrument.id.asset_class.to_string(),
            timeframe: timeframe.to_string(),
            stored_candles,
        })
        .collect::<Vec<_>>();

    Ok(Json(BulkSyncResponse {
        status: "synced",
        synced_instruments: items.len(),
        items,
    }))
}

pub async fn get_sync_history(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SyncHistoryQuery>,
) -> Result<Json<SyncHistoryResponse>, ApiError> {
    let jobs = load_recent_sync_jobs(&state, query.limit.unwrap_or(20)).await?;
    Ok(Json(SyncHistoryResponse {
        count: jobs.len(),
        jobs,
    }))
}
