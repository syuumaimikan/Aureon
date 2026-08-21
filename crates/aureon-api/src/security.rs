use axum::http::HeaderMap;

use crate::{error::ApiError, state::AppState};

pub fn require_api_key(headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    let Some(expected_key) = state.api_key.as_deref() else {
        return Ok(());
    };

    let provided_key = headers
        .get("x-api-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::Unauthorized("x-api-key header is required".to_string()))?;

    if provided_key == expected_key {
        Ok(())
    } else {
        Err(ApiError::Forbidden("invalid API key".to_string()))
    }
}

pub fn ensure_paper_trading_enabled(state: &AppState) -> Result<(), ApiError> {
    if state.paper_trading_enabled {
        Ok(())
    } else {
        Err(ApiError::ServiceUnavailable(
            "paper trading is disabled".to_string(),
        ))
    }
}
