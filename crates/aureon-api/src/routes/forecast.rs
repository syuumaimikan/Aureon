//! The endpoint the chart is built around.
//!
//! One call returns everything needed to draw a symbol: the real candles, the
//! live quote, the AI's projected continuation, the risk verdict, and the news
//! that shaped it. The frontend does not have to stitch six requests together
//! and reconcile their timestamps.

use std::sync::Arc;

use aureon_core::{
    decimal_to_f64, AssetClass, Candle, InstrumentId, MarketCalendar, MarketStatus, Quote,
    Timeframe,
};
use aureon_market::find_symbol;
use aureon_ml::CUSTOM_MODEL_KEY;
use aureon_news::NewsSignal;
use aureon_portfolio::PortfolioEngine;
use aureon_prediction::{
    apply_news_context, ChartForecast, ForecastEngine, NewsAdjustment, NewsContext,
    PredictionModelKey,
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{
        build_instrument, historical_request, load_candles, load_news_briefing, load_quote,
    },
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
    /// Model actually used, which may differ from the one requested when a
    /// custom model was not available.
    pub model: String,
    /// Set when the requested model could not be used, explaining why.
    pub model_note: Option<String>,
    pub candles: Vec<Candle>,
    pub quote: Option<Quote>,
    pub forecast: ChartForecast,
    pub decision: aureon_portfolio::SignalDecision,
    pub comparison: aureon_prediction::PredictionComparison,
    pub news_signal: Option<NewsSignal>,
    pub news_adjustment: NewsAdjustment,
    /// The forecast's full shape: a histogram and threshold probabilities.
    ///
    /// `None` when the interval it is derived from is unusable. Absent rather
    /// than flat, because a flat distribution would be a claim of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distribution: Option<aureon_prediction::distribution::ReturnDistribution>,
    /// What actually moved the number, decomposed from the ensemble weights
    /// and the news adjustment that were really applied.
    pub attribution: aureon_prediction::attribution::Attribution,
    /// Whether the exchange is trading right now, and when it next opens or
    /// closes. Included here so the chart never has to guess whether the last
    /// candle is live or hours old.
    pub market_status: MarketStatus,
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
    let requested_model = query
        .model
        .as_deref()
        .unwrap_or("ensemble")
        .trim()
        .to_string();
    let wants_custom_model = requested_model.eq_ignore_ascii_case(CUSTOM_MODEL_KEY)
        || requested_model.eq_ignore_ascii_case("custom");
    // The custom network is selected by name, not by the built-in enum, so
    // only parse the enum when a built-in model was actually asked for.
    let model_key = if wants_custom_model {
        PredictionModelKey::Ensemble
    } else {
        requested_model
            .parse::<PredictionModelKey>()
            .map_err(|_| ApiError::BadRequest(format!("unknown model: {requested_model}")))?
    };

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

    // Each model's own record adjusts its weight in the blend. Empty when
    // nothing is being recorded — which is the case with persistence off —
    // and an empty table means the regime prior is used unchanged.
    let skills = crate::services::model_skills(&state).await;

    let mut ensemble = PortfolioEngine::analyze_with_model_and_skills(
        instrument.clone(),
        candles.clone(),
        horizon_minutes,
        model_key,
        &skills,
    );

    // When the custom network is selected, its prediction replaces the
    // built-in one but still passes through the same risk gate. The built-in
    // comparison is kept so the UI can show what the heuristics thought.
    let mut active_model = model_key.to_string();
    let mut custom_model_note = None;
    if wants_custom_model {
        match state.custom_models.predict(
            &instrument,
            &timeframe.to_string(),
            &candles,
            bar_minutes,
        ) {
            Ok(prediction) => {
                active_model = prediction.model_version.clone();
                ensemble = PortfolioEngine::decide_with_prediction(
                    prediction,
                    &candles,
                    ensemble.comparison.clone(),
                );
            }
            Err(error) => {
                // Falling back silently would let the UI claim it is showing a
                // trained model when it is not.
                custom_model_note = Some(format!(
                    "No trained model for {} {}: {}. Showing the built-in ensemble instead.                      Train one with: cargo run -p aureon-ml --bin aureon-train -- --symbol {} --timeframe {}",
                    instrument.symbol,
                    timeframe,
                    error,
                    instrument.symbol,
                    timeframe
                ));
            }
        }
    }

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

    let calendar = MarketCalendar::for_instrument(asset_class, instrument.exchange.as_deref());
    let forecast = ForecastEngine::project(
        &candles,
        &adjusted_prediction,
        timeframe,
        horizon_steps,
        calendar,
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

    // Recorded before the outcome is known, which is the whole point: a
    // record written afterwards could be written selectively, and then the
    // accuracy it produces describes the record-keeping rather than the
    // model. Best-effort -- a ledger that is down must not fail a chart.
    record_prediction(
        &state,
        &instrument,
        timeframe,
        &decision.prediction,
        quote.as_ref(),
        &candles,
    )
    .await;

    // Both are derived from figures already computed above -- see the module
    // docs for why neither adds information the model did not state.
    //
    // The interval bounds are return fractions, not prices; the type says so
    // now because getting it wrong produces a spread a hundredth of its real
    // size, which renders as near-certainty rather than as an error.
    let distribution = aureon_prediction::distribution::from_return_interval(
        decimal_to_f64(&decision.prediction.expected_return),
        decimal_to_f64(&decision.prediction.interval.lower_bound),
        decimal_to_f64(&decision.prediction.interval.upper_bound),
        decision.prediction.interval.confidence_level,
    );

    let attribution = aureon_prediction::attribution::attribute(
        &ensemble.comparison,
        decimal_to_f64(&decision.prediction.expected_return),
        // The figure the news layer actually applied, not a re-derivation.
        if news_adjustment.applied {
            news_adjustment.return_delta
        } else {
            0.0
        },
    );

    Ok(Json(ForecastResponse {
        symbol: instrument.symbol.clone(),
        asset_class: instrument.asset_class.to_string(),
        exchange: instrument.exchange.clone(),
        display_name,
        display_name_ja,
        timeframe: timeframe.to_string(),
        source,
        model: active_model,
        model_note: custom_model_note,
        candles,
        quote,
        forecast,
        decision,
        comparison: ensemble.comparison,
        news_signal,
        distribution,
        attribution,
        news_adjustment,
        market_status: calendar.status(),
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

/// Write one forecast into the ledger.
///
/// Failures are logged and swallowed. Keeping score is worth doing and not
/// worth failing a user's chart over.
async fn record_prediction(
    state: &Arc<AppState>,
    instrument: &InstrumentId,
    timeframe: Timeframe,
    prediction: &aureon_core::AiPrediction,
    quote: Option<&aureon_core::Quote>,
    candles: &[aureon_core::Candle],
) {
    use aureon_prediction::scorecard::{resolve_at, RecordedPrediction};

    // The price the forecast is measured against. The live quote when there
    // is one, the last close otherwise; without either there is nothing to
    // score against later, so nothing is recorded.
    let reference_price = quote
        .map(|quote| decimal_to_f64(&quote.last_price))
        .filter(|price| *price > 0.0)
        .or_else(|| {
            candles
                .last()
                .map(|candle| decimal_to_f64(&candle.close))
                .filter(|price| *price > 0.0)
        });

    let Some(reference_price) = reference_price else {
        return;
    };

    let made_at = prediction.generated_at;
    let recorded = RecordedPrediction {
        id: prediction.id.to_string(),
        symbol: instrument.symbol.clone(),
        asset_class: instrument.asset_class.to_string(),
        exchange: instrument.exchange.clone(),
        timeframe: timeframe.to_string(),
        model: prediction.model_version.clone(),
        made_at,
        resolve_at: resolve_at(made_at, prediction.horizon_minutes),
        reference_price,
        probability_up: prediction.probabilities.bullish,
        probability_down: prediction.probabilities.bearish,
        expected_return: decimal_to_f64(&prediction.expected_return),
        confidence: prediction.confidence_score,
        interval_low: decimal_to_f64(&prediction.interval.lower_bound),
        interval_high: decimal_to_f64(&prediction.interval.upper_bound),
        outcome: None,
    };

    if let Err(error) = state.predictions.record(&recorded).await {
        tracing::debug!(error = ?error, "could not record a prediction");
    }
}
