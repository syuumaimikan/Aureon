use std::sync::Arc;

use aureon_core::AssetClass;
use aureon_news::{AssetNewsImpact, NewsIntelligence, NewsItem, SymbolNewsBriefing};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{build_instrument, load_news_briefing},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct NewsQuery {
    pub limit: Option<usize>,
    pub symbol: Option<String>,
    pub asset_class: Option<String>,
    pub exchange: Option<String>,
    /// `en` or `ja`. Japanese pulls JP-language coverage, which is the only
    /// way to get useful headlines for most TSE tickers.
    pub language: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NewsResponse {
    pub count: usize,
    pub live: bool,
    pub items: Vec<NewsItem>,
    pub impact: Option<AssetNewsImpact>,
}

/// Headlines, optionally scoped to one symbol.
///
/// Without a symbol this serves the general wire; with one it pulls that
/// instrument's live coverage.
pub async fn get_news(
    State(state): State<Arc<AppState>>,
    Query(query): Query<NewsQuery>,
) -> Result<Json<NewsResponse>, ApiError> {
    let limit = query.limit.unwrap_or(8).clamp(1, 50);

    let Some(symbol) = query
        .symbol
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    else {
        let items = NewsIntelligence::briefing(limit);
        return Ok(Json(NewsResponse {
            count: items.len(),
            live: false,
            items,
            impact: None,
        }));
    };

    let briefing = briefing_for(&state, symbol, &query, limit).await?;

    Ok(Json(NewsResponse {
        count: briefing.items.len(),
        live: state.news_live,
        items: briefing.items,
        impact: Some(briefing.impact),
    }))
}

/// The full briefing: headlines, social chatter, and the distilled signal the
/// prediction layer consumes.
pub async fn get_briefing(
    State(state): State<Arc<AppState>>,
    Query(query): Query<NewsQuery>,
) -> Result<Json<SymbolNewsBriefing>, ApiError> {
    let limit = query.limit.unwrap_or(12).clamp(1, 50);
    let symbol = query
        .symbol
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("symbol is required".to_string()))?;

    Ok(Json(briefing_for(&state, symbol, &query, limit).await?))
}

async fn briefing_for(
    state: &Arc<AppState>,
    symbol: &str,
    query: &NewsQuery,
    limit: usize,
) -> Result<SymbolNewsBriefing, ApiError> {
    // Asset class only affects the vendor symbol used for the company feed, so
    // an omitted value falls back to equities rather than failing the request.
    let asset_class = query
        .asset_class
        .as_deref()
        .unwrap_or("stock")
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let instrument = build_instrument(symbol, asset_class, query.exchange.as_deref())?;
    let language = match query.language.as_deref().map(str::trim).unwrap_or("en") {
        value if value.eq_ignore_ascii_case("ja") => "ja",
        _ => "en",
    };

    Ok(load_news_briefing(state, &instrument, language, limit).await)
}
