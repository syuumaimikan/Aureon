//! The research assistant.
//!
//! A question comes in; the route works out what it is asking for, fetches
//! only the evidence that intent actually needs, and hands both to
//! `aureon-assistant` to render.
//!
//! Fetching per intent rather than fetching everything is deliberate. A
//! question about price action does not need the news feed, and pulling it
//! anyway would put an upstream RSS request behind a question that could be
//! answered from cached candles. The cost shows up as latency on the one
//! interaction where a user is waiting for a sentence.

use std::{str::FromStr, sync::Arc};

use aureon_assistant::{classify, compose, Answer, Evidence, Intent, Language};
use aureon_core::{decimal_to_f64, AssetClass, Timeframe};
use aureon_portfolio::PortfolioEngine;
use aureon_prediction::PredictionModelKey;
use aureon_risk::var;
use aureon_screener::compute_metrics;
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{build_instrument, historical_request, load_candles, load_news_briefing},
    state::AppState,
};

/// The longest question the route will consider.
///
/// Classification is substring matching, so a megabyte of text would be
/// scanned for every keyword. Nothing useful is asked in more than this.
const MAX_QUESTION: usize = 500;

/// Bars fetched for an answer.
const BARS: usize = 300;

#[derive(Debug, Deserialize)]
pub struct AskRequest {
    pub question: String,
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    #[serde(default = "default_timeframe")]
    pub timeframe: String,
    #[serde(default = "default_language")]
    pub language: String,
}

fn default_timeframe() -> String {
    "d1".to_string()
}
fn default_language() -> String {
    "en".to_string()
}

#[derive(Debug, Serialize)]
pub struct AskResponse {
    /// Echoed so a transcript shows what was asked alongside what was said.
    pub question: String,
    pub symbol: String,
    pub answer: Answer,
}

pub async fn ask(
    State(state): State<Arc<AppState>>,
    Json(request): Json<AskRequest>,
) -> Result<Json<AskResponse>, ApiError> {
    let question = request.question.trim();
    if question.is_empty() {
        return Err(ApiError::BadRequest("question cannot be empty".to_string()));
    }
    if question.chars().count() > MAX_QUESTION {
        return Err(ApiError::BadRequest(format!(
            "question is longer than {MAX_QUESTION} characters"
        )));
    }

    let asset_class = AssetClass::from_str(&request.asset_class)
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = Timeframe::from_str(&request.timeframe)
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;
    let language = Language::parse(&request.language);

    let instrument = build_instrument(&request.symbol, asset_class, request.exchange.as_deref())?;
    let intent = classify(question);

    // Candles back everything except a pure news question, and even there the
    // display name is worth having.
    let candles = {
        let bars_request = historical_request(instrument.clone(), timeframe, BARS)?;
        load_candles(&state, bars_request)
            .await
            .map(|(_, candles)| candles)
            .unwrap_or_default()
    };

    let needs_prices = matches!(
        intent,
        Intent::PriceAction | Intent::Risk | Intent::Portfolio | Intent::TradingAdvice
    );
    let needs_forecast = matches!(intent, Intent::Forecast | Intent::TradingAdvice);
    let needs_news = matches!(intent, Intent::News);

    let metrics = (needs_prices && !candles.is_empty())
        .then(|| compute_metrics(&candles, periods_per_year(timeframe, asset_class)))
        .flatten();

    let risk = (matches!(
        intent,
        Intent::Risk | Intent::Portfolio | Intent::TradingAdvice
    ) && candles.len() > 2)
        .then(|| {
            let closes: Vec<f64> = candles
                .iter()
                .map(|candle| decimal_to_f64(&candle.close))
                .filter(|price| *price > 0.0)
                .collect();
            let returns: Vec<f64> = closes
                .windows(2)
                .map(|pair| (pair[1] - pair[0]) / pair[0])
                .filter(|value| value.is_finite())
                .collect();
            var::profile(&returns, periods_per_year(timeframe, asset_class))
        });

    let bar_minutes = (timeframe.bar_duration().num_seconds() / 60).max(1) as u32;
    let decision = (needs_forecast && candles.len() > 20).then(|| {
        PortfolioEngine::analyze_with_model(
            instrument.clone(),
            candles.clone(),
            bar_minutes * 5,
            PredictionModelKey::Ensemble,
        )
    });

    // Fetched only for a news question; the loader already falls back to an
    // empty briefing rather than failing, so a feed that is down produces an
    // answer saying the coverage is empty rather than a 503 for a question
    // that could still have been partly answered.
    let briefing = if needs_news {
        Some(load_news_briefing(&state, &instrument, &request.language, 12).await)
    } else {
        None
    };

    let display_name =
        aureon_market::universe::find_symbol(&instrument.symbol, instrument.exchange.as_deref())
            .map(|entry| match language {
                Language::Japanese => entry.display_name_ja.clone(),
                Language::English => entry.display_name.clone(),
            })
            .unwrap_or_else(|| instrument.symbol.clone());

    let evidence = Evidence {
        symbol: instrument.symbol.clone(),
        display_name,
        metrics: metrics.as_ref(),
        news: briefing.as_ref(),
        risk: risk.as_ref(),
        prediction: decision.as_ref().map(|entry| &entry.decision.prediction),
        observations: candles.len(),
        timeframe: timeframe.to_string(),
    };

    Ok(Json(AskResponse {
        question: question.to_string(),
        symbol: instrument.symbol,
        answer: compose(intent, &evidence, language),
    }))
}

/// Bars per year, so volatility is annualised by the right figure.
fn periods_per_year(timeframe: Timeframe, asset_class: AssetClass) -> f64 {
    let trading_days = if matches!(asset_class, AssetClass::Crypto) {
        365.0
    } else {
        252.0
    };
    let hours_per_day = if matches!(asset_class, AssetClass::Crypto) {
        24.0
    } else {
        6.5
    };

    match timeframe {
        Timeframe::M1 => trading_days * hours_per_day * 60.0,
        Timeframe::M5 => trading_days * hours_per_day * 12.0,
        Timeframe::M15 => trading_days * hours_per_day * 4.0,
        Timeframe::H1 => trading_days * hours_per_day,
        Timeframe::H4 => trading_days * hours_per_day / 4.0,
        Timeframe::D1 => trading_days,
        Timeframe::W1 => 52.0,
    }
}

#[cfg(test)]
mod tests {
    use super::{periods_per_year, MAX_QUESTION};
    use aureon_assistant::{classify, Intent, Language};
    use aureon_core::{AssetClass, Timeframe};

    #[test]
    fn the_language_parameter_selects_the_answer_language() {
        assert_eq!(Language::parse("ja"), Language::Japanese);
        assert_eq!(Language::parse("ja-JP"), Language::Japanese);
        assert_eq!(Language::parse("en"), Language::English);
        // Anything unrecognised falls back to English rather than failing:
        // an answer in the wrong language beats no answer.
        assert_eq!(Language::parse("xx"), Language::English);
    }

    #[test]
    fn only_the_intents_that_need_news_will_fetch_it() {
        // The routing this endpoint's latency depends on: a price question
        // must not put an upstream RSS request in front of the answer.
        assert_eq!(classify("how has this moved"), Intent::PriceAction);
        assert_ne!(classify("how has this moved"), Intent::News);
    }

    #[test]
    fn the_question_length_cap_is_large_enough_to_be_irrelevant_to_real_use() {
        const { assert!(MAX_QUESTION >= 200) };
    }

    #[test]
    fn crypto_is_annualised_over_every_day_of_the_year() {
        assert_eq!(periods_per_year(Timeframe::D1, AssetClass::Crypto), 365.0);
        assert_eq!(periods_per_year(Timeframe::D1, AssetClass::Stock), 252.0);
    }
}
