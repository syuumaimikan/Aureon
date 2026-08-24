use aureon_news::{AssetNewsImpact, NewsIntelligence, NewsItem};
use axum::{extract::Query, Json};
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

#[derive(Debug, Deserialize)]
pub struct NewsQuery {
    pub limit: Option<usize>,
    pub symbol: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NewsResponse {
    pub count: usize,
    pub items: Vec<NewsItem>,
    pub impact: Option<AssetNewsImpact>,
}

pub async fn get_news(Query(query): Query<NewsQuery>) -> Result<Json<NewsResponse>, ApiError> {
    let limit = query.limit.unwrap_or(8).clamp(1, 50);
    let items = NewsIntelligence::briefing(limit);
    let impact = query
        .symbol
        .as_deref()
        .map(|symbol| NewsIntelligence::impact_for_symbol(&items, symbol));

    Ok(Json(NewsResponse {
        count: items.len(),
        items,
        impact,
    }))
}
