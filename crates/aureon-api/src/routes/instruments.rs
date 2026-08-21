use std::sync::Arc;

use axum::{extract::State, http::HeaderMap, Json};
use serde::{Deserialize, Serialize};

use aureon_core::AssetClass;
use aureon_market::MarketInstrument;

use crate::{
    error::ApiError,
    security::require_api_key,
    services::{load_instruments, upsert_instruments},
    state::AppState,
};

#[derive(Debug, Serialize)]
pub struct InstrumentsResponse {
    pub source: String,
    pub count: usize,
    pub instruments: Vec<MarketInstrument>,
}

#[derive(Debug, Deserialize)]
pub struct UpsertInstrumentItem {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub display_name: String,
    pub is_active: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct UpsertInstrumentsRequest {
    pub instruments: Vec<UpsertInstrumentItem>,
}

#[derive(Debug, Serialize)]
pub struct UpsertInstrumentsResponse {
    pub status: &'static str,
    pub upserted: usize,
}

pub async fn list_instruments(
    State(state): State<Arc<AppState>>,
) -> Result<Json<InstrumentsResponse>, ApiError> {
    let (source, instruments) = load_instruments(&state).await?;

    Ok(Json(InstrumentsResponse {
        source,
        count: instruments.len(),
        instruments,
    }))
}

pub async fn upsert_instrument_universe(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<UpsertInstrumentsRequest>,
) -> Result<Json<UpsertInstrumentsResponse>, ApiError> {
    require_api_key(&headers, &state)?;

    if payload.instruments.is_empty() {
        return Err(ApiError::BadRequest(
            "at least one instrument is required".to_string(),
        ));
    }

    let instruments = payload
        .instruments
        .into_iter()
        .map(|item| {
            let asset_class = item
                .asset_class
                .parse::<AssetClass>()
                .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
            let mut instrument =
                MarketInstrument::new(&item.symbol, asset_class, &item.display_name);
            if let Some(exchange) = item
                .exchange
                .as_deref()
                .filter(|value| !value.trim().is_empty())
            {
                instrument = instrument.with_exchange(exchange);
            }
            instrument.is_active = item.is_active.unwrap_or(true);
            Ok(instrument)
        })
        .collect::<Result<Vec<_>, ApiError>>()?;

    upsert_instruments(&state, &instruments).await?;

    Ok(Json(UpsertInstrumentsResponse {
        status: "upserted",
        upserted: instruments.len(),
    }))
}
