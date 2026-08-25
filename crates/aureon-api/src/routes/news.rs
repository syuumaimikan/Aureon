use std::sync::Arc;

use aureon_core::AssetClass;
use aureon_news::{
    region_for_exchange, AssetNewsImpact, EventKind, NewsFilter, NewsIntelligence, NewsItem,
    Region, SentimentLabel, SymbolNewsBriefing, ALL_REGIONS,
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::OptionalAccount,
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

// ------------------------------------------------------------- market wire

#[derive(Debug, Deserialize)]
pub struct WireQuery {
    /// Comma-separated regions, e.g. `jp,us`. Defaults to a sensible set.
    pub regions: Option<String>,
    /// Comma-separated symbols; only stories mentioning one are kept.
    pub symbols: Option<String>,
    /// `true` to use the signed-in user's favourites as the symbol filter.
    pub favorites: Option<bool>,
    /// Comma-separated event kinds, e.g. `earnings,macro`.
    pub events: Option<String>,
    /// Comma-separated sentiment labels, e.g. `positive,negative`.
    pub sentiments: Option<String>,
    /// Free-text search over headline and summary.
    pub query: Option<String>,
    pub min_impact: Option<f64>,
    pub max_age_hours: Option<i64>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct WireResponse {
    pub count: usize,
    pub live: bool,
    /// Which regions were actually fetched, so a client can show its filter
    /// state from the response rather than assuming its request was honoured.
    pub regions: Vec<String>,
    /// How many items existed before filtering. A user who filters a wire down
    /// to nothing should be able to tell that from an empty feed.
    pub total_before_filter: usize,
    pub items: Vec<NewsItem>,
    /// The regions this build offers, so a client needs no hardcoded list.
    pub available_regions: Vec<RegionOption>,
}

#[derive(Debug, Serialize)]
pub struct RegionOption {
    pub id: String,
    pub label: String,
    pub language: String,
}

fn split_list(value: Option<&String>) -> Vec<String> {
    value
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|piece| !piece.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_event(value: &str) -> Option<EventKind> {
    match value.trim().to_ascii_lowercase().as_str() {
        "earnings" => Some(EventKind::Earnings),
        "macro" => Some(EventKind::Macro),
        "regulation" => Some(EventKind::Regulation),
        "geopolitics" => Some(EventKind::Geopolitics),
        "product" => Some(EventKind::Product),
        "flow" => Some(EventKind::Flow),
        "unknown" => Some(EventKind::Unknown),
        _ => None,
    }
}

fn parse_sentiment(value: &str) -> Option<SentimentLabel> {
    match value.trim().to_ascii_lowercase().as_str() {
        "positive" | "up" => Some(SentimentLabel::Positive),
        "neutral" => Some(SentimentLabel::Neutral),
        "negative" | "down" => Some(SentimentLabel::Negative),
        _ => None,
    }
}

/// The market wire: business headlines across regions, filtered.
///
/// This is the general feed rather than a symbol's coverage — the thing a
/// trader leaves open. Filtering happens after the fetch so the same filter
/// behaves identically against live feeds and the offline fallback, and so the
/// response can report how much was dropped.
pub async fn get_wire(
    State(state): State<Arc<AppState>>,
    OptionalAccount(caller): OptionalAccount,
    Query(query): Query<WireQuery>,
) -> Result<Json<WireResponse>, ApiError> {
    let limit = query.limit.unwrap_or(30).clamp(1, 120);

    let requested = split_list(query.regions.as_ref());
    let regions: Vec<Region> = if requested.is_empty() {
        // A signed-in user's favourites imply where they read: someone holding
        // TSE tickers should not have to ask for Japanese news every time.
        let from_favorites: Vec<Region> = caller
            .as_ref()
            .map(|caller| {
                let mut regions: Vec<Region> = caller
                    .account
                    .favorites
                    .iter()
                    .map(|entry| region_for_exchange(entry.exchange.as_deref()))
                    .collect();
                regions.dedup();
                regions
            })
            .unwrap_or_default();

        if from_favorites.is_empty() {
            vec![Region::Global, Region::UnitedStates]
        } else {
            let mut regions = vec![Region::Global];
            for region in from_favorites {
                if !regions.contains(&region) {
                    regions.push(region);
                }
            }
            regions.truncate(4);
            regions
        }
    } else {
        let mut parsed = Vec::new();
        for value in &requested {
            let region = value.parse::<Region>().map_err(|_| {
                ApiError::BadRequest(format!("'{value}' is not a region this build knows about"))
            })?;
            if !parsed.contains(&region) {
                parsed.push(region);
            }
        }
        parsed
    };

    // Favourites as a symbol filter, when asked for and available.
    let mut symbols = split_list(query.symbols.as_ref());
    if query.favorites.unwrap_or(false) {
        if let Some(caller) = &caller {
            for entry in &caller.account.favorites {
                if !symbols
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&entry.symbol))
                {
                    symbols.push(entry.symbol.clone());
                }
            }
        }
    }

    let filter = NewsFilter {
        symbols,
        events: split_list(query.events.as_ref())
            .iter()
            .filter_map(|value| parse_event(value))
            .collect(),
        sentiments: split_list(query.sentiments.as_ref())
            .iter()
            .filter_map(|value| parse_sentiment(value))
            .collect(),
        min_impact: query.min_impact.unwrap_or(0.0).clamp(0.0, 1.0),
        query: query.query.clone().unwrap_or_default(),
        max_age_hours: query.max_age_hours.filter(|hours| *hours > 0),
    };

    let merged = if state.news_live {
        let per_region = (limit / regions.len().max(1) + 5).clamp(5, 50);
        let wire = NewsIntelligence::market_wire(&state.news_client, &regions, per_region).await;
        NewsIntelligence::merge_wire(wire)
    } else {
        NewsIntelligence::briefing(limit)
    };

    let total_before_filter = merged.len();
    let mut items = filter.apply(merged);
    items.truncate(limit);

    Ok(Json(WireResponse {
        count: items.len(),
        live: state.news_live,
        regions: regions.iter().map(|r| r.as_str().to_string()).collect(),
        total_before_filter,
        items,
        available_regions: ALL_REGIONS
            .iter()
            .map(|region| RegionOption {
                id: region.as_str().to_string(),
                label: region.label().to_string(),
                language: region.language().to_string(),
            })
            .collect(),
    }))
}

// ------------------------------------------------------------- in-app reader

/// Read an article in place, as an attributed excerpt.
///
/// # Why this returns an excerpt rather than the page
///
/// Publishers own what they write. A reader that silently republishes their
/// pages in full is giving away something that is not Aureon's to give,
/// however convenient it would be — so the extract is capped, the source and
/// canonical link always travel with it, and the client shows both.
///
/// The URL comes from a news feed, and a feed is not a trusted source. See
/// [`aureon_news::article`] for the server-side request forgery guard, which
/// refuses by default rather than blocking known-bad hosts.
pub async fn read_article(
    Query(query): Query<ReadArticleQuery>,
) -> Result<Json<aureon_news::article::Article>, ApiError> {
    use aureon_news::article::{fetch_article, ArticleError};

    let source = query.source.unwrap_or_else(|| "the publisher".to_string());

    fetch_article(&query.url, &source)
        .await
        .map(Json)
        .map_err(|error| match error {
            // The caller can act on all of these; none is a server fault.
            ArticleError::UnsupportedScheme
            | ArticleError::Blocked
            | ArticleError::NotReadable
            | ArticleError::AggregatorInterstitial => ApiError::BadRequest(error.to_string()),
            other => ApiError::ServiceUnavailable(other.to_string()),
        })
}

#[derive(Debug, serde::Deserialize)]
pub struct ReadArticleQuery {
    pub url: String,
    /// Shown as the attribution. Taken from the feed entry the link came
    /// from, because the page itself is not a reliable place to ask.
    pub source: Option<String>,
}
