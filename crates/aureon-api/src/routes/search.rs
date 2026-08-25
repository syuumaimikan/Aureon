use std::sync::Arc;

use aureon_market::{
    catalog_for_venue, full_catalog, resolve_symbols_in_sector, CatalogEntry, MarketVenue,
    SymbolSearchResult,
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{error::ApiError, state::AppState};

#[derive(Debug, Deserialize)]
pub struct SymbolSearchQuery {
    /// Free text: ticker, English name, or Japanese name.
    pub q: Option<String>,
    /// Narrow to one venue (`tse`, `us`, `crypto`, `forex`, `index`, `commodity`).
    pub venue: Option<String>,
    /// Narrow to one sector, as listed by `/api/v1/sectors`.
    pub sector: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct SymbolSearchResponse {
    pub query: String,
    pub count: usize,
    pub results: Vec<SymbolSearchResult>,
    /// Whether a live provider is answering as well as the bundled catalog.
    ///
    /// Sent so a client can say so. Without it the catalog looks like the
    /// whole of what exists, and a user who does not find their ticker
    /// concludes it is unsupported rather than mistyped.
    pub live_lookup: bool,
    /// How many instruments the bundled catalog holds, for the same reason.
    pub catalog_size: usize,
}

#[derive(Debug, Serialize)]
pub struct VenueSummary {
    pub venue: MarketVenue,
    pub key: &'static str,
    pub display_name: &'static str,
    pub instrument_count: usize,
}

#[derive(Debug, Serialize)]
pub struct CatalogResponse {
    pub total: usize,
    pub venues: Vec<VenueSummary>,
    pub instruments: Vec<CatalogEntry>,
}

/// Resolve a query against the bundled catalog, then the live provider.
///
/// The catalog answers instantly and offline; the provider covers every other
/// listed JP/US ticker. Both are merged into one ranked list.
pub async fn search_symbols(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SymbolSearchQuery>,
) -> Result<Json<SymbolSearchResponse>, ApiError> {
    let text = query.q.unwrap_or_default();
    let limit = query.limit.unwrap_or(20).clamp(1, 50);

    let requested_venue = query.venue.as_deref().map(parse_venue).transpose()?;
    let requested_sector = query
        .sector
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    // Fetch extra when filtering, since both filters run after ranking.
    let filtering = requested_venue.is_some() || requested_sector.is_some();
    let fetch_limit = if filtering {
        (limit * 3).min(50)
    } else {
        limit
    };

    let mut results = resolve_symbols_in_sector(
        state.symbol_search.as_deref(),
        &text,
        requested_sector.as_deref(),
        fetch_limit,
    )
    .await;

    if let Some(venue) = requested_venue {
        results.retain(|result| result.venue == venue);
    }

    results.truncate(limit);

    Ok(Json(SymbolSearchResponse {
        query: text,
        count: results.len(),
        results,
        live_lookup: state.symbol_search.is_some(),
        catalog_size: full_catalog().len(),
    }))
}

#[derive(Debug, Serialize)]
pub struct SectorSummary {
    pub name: String,
    pub instrument_count: usize,
}

/// Sectors the catalog can filter by.
pub async fn list_sectors() -> Json<Vec<SectorSummary>> {
    Json(
        aureon_market::sectors()
            .into_iter()
            .map(|(name, instrument_count)| SectorSummary {
                name,
                instrument_count,
            })
            .collect(),
    )
}

/// The full bundled catalog, optionally narrowed to one venue.
pub async fn get_catalog(
    Query(query): Query<SymbolSearchQuery>,
) -> Result<Json<CatalogResponse>, ApiError> {
    let venues = MarketVenue::all()
        .into_iter()
        .map(|venue| VenueSummary {
            venue,
            key: venue.as_str(),
            display_name: venue.display_name(),
            instrument_count: catalog_for_venue(venue).len(),
        })
        .collect::<Vec<_>>();

    let instruments = match query.venue.as_deref().map(parse_venue).transpose()? {
        Some(venue) => catalog_for_venue(venue).into_iter().cloned().collect(),
        None => full_catalog().to_vec(),
    };

    Ok(Json(CatalogResponse {
        total: full_catalog().len(),
        venues,
        instruments,
    }))
}

fn parse_venue(value: &str) -> Result<MarketVenue, ApiError> {
    MarketVenue::all()
        .into_iter()
        .find(|venue| venue.as_str().eq_ignore_ascii_case(value.trim()))
        .ok_or_else(|| ApiError::BadRequest(format!("unknown venue: {value}")))
}
