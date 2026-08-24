//! The endpoint the chart is built around.
//!
//! One call returns everything needed to draw a symbol: the real candles, the
//! live quote, the AI's projected continuation, the risk verdict, and the news
//! that shaped it. The frontend does not have to stitch six requests together
//! and reconcile their timestamps.

use std::sync::Arc;

use aureon_core::{AssetClass, Candle, InstrumentId, Quote, Timeframe};
use aureon_market::find_symbol;
use aureon_news::NewsSignal;
use aureon_portfolio::PortfolioEngine;
use aureon_prediction::{
    apply_news_context, ChartForecast, ForecastEngine, NewsAdjustment, NewsContext,
    PredictionModelKey, SessionCalendar,
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{build_instrument, historical_request, load_candles, load_news_briefing, load_quote},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ForecastQuery {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub exchange: Option<String>,
    /// How many historical bars to load. More history means a better
    /// volatility estimate and a more honest cone.
    pub limit: Option<usize>,
    /// How many future bars to project.
    pub horizon_steps: Option<u32>,
    /// Which model to use: `ensemble`, `baseline`, `momentum`,
    /// `mean_reversion`, or `regime_aware`.
    pub model: Option<String>,
    /// `en` or `ja`. Selects the news language and the narrative shown.
    pub language: Option<String>,
    /// Set false to skip the news pass entirely (faster, price-only).
    pub include_news: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct ForecastResponse {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub display_name: String,
    pub display_name_ja: String,
    pub timeframe: String,
    pub source: String,
    pub model: String,
    pub candles: Vec<Candle>,
    pub quote: Option<Quote>,
    pub forecast: ChartForecast,
    pub decision: aureon_portfolio::SignalDecision,
    pub comparison: aureon_prediction::PredictionComparison,
    pub news_signal: Option<NewsSignal>,
    pub news_adjustment: NewsAdjustment,
}

/// Historical candles plus the AI's projected continuation.
pub async fn get_forecast(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ForecastQuery>,
) -> Result<Json<ForecastResponse>, ApiError> {
    let asset_class = query
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = query
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;
    let model_key = query
        .model
        .as_deref()
        .unwrap_or("ensemble")
        .parse::<PredictionModelKey>()
        .map_err(|_| ApiError::BadRequest("model is invalid".to_string()))?;

    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;
    let limit = query.limit.unwrap_or(200).clamp(20, 500);
    let horizon_steps = query.horizon_steps.unwrap_or(24).clamp(1, 120);
    let language = normalize_language(query.language.as_deref());

    let request = historical_request(instrument.clone(), timeframe, limit)?;
    let (source, candles) = load_candles(&state, request).await?;

    if candles.len() < 20 {
        return Err(ApiError::ServiceUnavailable(format!(
            "only {} candles available for {}; need at least 20 to forecast",
            candles.len(),
            instrument.symbol
        )));
    }

    // The horizon the models reason about must match the horizon the chart
    // draws, or the projected path will not land on the predicted return.
    let bar_minutes = (timeframe.bar_duration().num_seconds() / 60).max(1) as u32;
    let horizon_minutes = bar_minutes * horizon_steps;

    let ensemble = PortfolioEngine::analyze_with_model(
        instrument.clone(),
        candles.clone(),
        horizon_minutes,
        model_key,
    );

    // News runs after the price models so its effect is a visible delta rather
    // than a hidden input.
    let (news_signal, context) = if query.include_news.unwrap_or(true) {
        let briefing = load_news_briefing(&state, &instrument, &language, 12).await;
        let signal = briefing.signal.clone();
        let context = NewsContext {
            bias: signal.bias,
            confidence: signal.confidence,
            attention: signal.attention,
        };
        (Some(signal), context)
    } else {
        (None, NewsContext::neutral())
    };

    let (adjusted_prediction, news_adjustment) =
        apply_news_context(&ensemble.decision.prediction, context);

    let forecast = ForecastEngine::project(
        &candles,
        &adjusted_prediction,
        timeframe,
        horizon_steps,
        SessionCalendar::for_asset_class(asset_class),
    )
    .ok_or_else(|| {
        ApiError::ServiceUnavailable(
            "not enough usable price history to build a forecast".to_string(),
        )
    })?;

    // A stale quote is not a reason to fail the chart.
    let quote = load_quote(&state, instrument.clone())
        .await
        .ok()
        .map(|(_, quote)| quote);

    let (display_name, display_name_ja) = display_names(&instrument);

    let mut decision = ensemble.decision;
    decision.prediction = adjusted_prediction;

    Ok(Json(ForecastResponse {
        symbol: instrument.symbol.clone(),
        asset_class: instrument.asset_class.to_string(),
        exchange: instrument.exchange.clone(),
        display_name,
        display_name_ja,
        timeframe: timeframe.to_string(),
        source,
        model: model_key.to_string(),
        candles,
        quote,
        forecast,
        decision,
        comparison: ensemble.comparison,
        news_signal,
        news_adjustment,
    }))
}

/// Catalog labels when the symbol is known, otherwise the ticker itself.
fn display_names(instrument: &InstrumentId) -> (String, String) {
    match find_symbol(&instrument.symbol, instrument.exchange.as_deref()) {
        Some(entry) => (entry.display_name.clone(), entry.display_name_ja.clone()),
        None => (instrument.symbol.clone(), instrument.symbol.clone()),
    }
}

fn normalize_language(language: Option<&str>) -> String {
    match language.map(str::trim).unwrap_or("en") {
        value if value.eq_ignore_ascii_case("ja") => "ja".to_string(),
        _ => "en".to_string(),
    }
}
