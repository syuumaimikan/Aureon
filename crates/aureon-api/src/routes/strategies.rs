//! Trading bots: store, validate, dry-run, and execute.
//!
//! Evaluation is split from execution deliberately. `/evaluate` answers "what
//! would this bot do right now?" without touching the account, which is the
//! only safe way to inspect a strategy someone else wrote. `/execute` performs
//! the fill, and goes through the same demo-mode gate as a manual order.

use std::sync::Arc;

use aureon_core::{decimal_to_f64, AssetClass, MarketCalendar, Timeframe};
use aureon_paper_trading::{OrderRequest, OrderSource, PaperTradingEngine};
use aureon_portfolio::PortfolioEngine;
use aureon_strategy::{
    presets, AiSnapshot, EvaluationContext, PositionSnapshot, Strategy, StrategyDecision,
    StrategyEngine, StrategyIssue,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    security::{ensure_paper_trading_enabled, require_api_key},
    services::{
        build_instrument, historical_request, load_candles, load_news_briefing, load_paper_account,
        load_quote, save_paper_account,
    },
    state::AppState,
};

#[derive(Debug, Serialize)]
pub struct StrategyListResponse {
    /// Bots the user saved.
    pub saved: Vec<Strategy>,
    /// Ready-made examples, all shipped disabled.
    pub presets: Vec<Strategy>,
}

pub async fn list_strategies(State(state): State<Arc<AppState>>) -> Json<StrategyListResponse> {
    let saved = state
        .strategies
        .lock()
        .await
        .values()
        .cloned()
        .collect::<Vec<_>>();

    Json(StrategyListResponse {
        saved,
        presets: presets::all(),
    })
}

#[derive(Debug, Serialize)]
pub struct ValidationResponse {
    pub valid: bool,
    pub issues: Vec<StrategyIssue>,
    /// Bars of history the rules need before they can be evaluated.
    pub required_history: usize,
}

/// Check a strategy without saving it, so a builder can validate as you type.
pub async fn validate_strategy(Json(strategy): Json<Strategy>) -> Json<ValidationResponse> {
    let issues = strategy.validate();
    Json(ValidationResponse {
        valid: issues.is_empty(),
        issues,
        required_history: strategy.required_history(),
    })
}

/// Save a strategy, rejecting one that could never work.
pub async fn save_strategy(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(strategy): Json<Strategy>,
) -> Result<Json<Strategy>, ApiError> {
    require_api_key(&headers, &state)?;

    let issues = strategy.validate();
    if !issues.is_empty() {
        return Err(ApiError::BadRequest(format!(
            "strategy is not valid: {}",
            issues
                .iter()
                .map(|issue| format!("{}: {}", issue.field, issue.message))
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }

    state
        .strategies
        .lock()
        .await
        .insert(strategy.id.clone(), strategy.clone());
    Ok(Json(strategy))
}

pub async fn get_strategy(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Strategy>, ApiError> {
    // A preset is fetchable by id too, so the builder can open one to edit.
    if let Some(strategy) = state.strategies.lock().await.get(&id) {
        return Ok(Json(strategy.clone()));
    }
    presets::all()
        .into_iter()
        .find(|preset| preset.id == id)
        .map(Json)
        .ok_or_else(|| ApiError::BadRequest(format!("no strategy with id {id}")))
}

#[derive(Debug, Serialize)]
pub struct DeleteResponse {
    pub deleted: bool,
}

pub async fn delete_strategy(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<DeleteResponse>, ApiError> {
    require_api_key(&headers, &state)?;
    let deleted = state.strategies.lock().await.remove(&id).is_some();
    Ok(Json(DeleteResponse { deleted }))
}

#[derive(Debug, Deserialize)]
pub struct EvaluateQuery {
    /// Which of the strategy's instruments to evaluate. Defaults to the first.
    pub symbol: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EvaluateResponse {
    pub strategy_id: String,
    pub strategy_name: String,
    pub symbol: String,
    pub price: f64,
    pub market_open: bool,
    pub candles_used: usize,
    pub decision: StrategyDecision,
    /// What the AI contributed to the decision, so the trace is complete.
    pub ai: Option<AiSnapshot>,
    pub news_sentiment: Option<f64>,
}

/// Dry-run a stored strategy against live data. Places no orders.
pub async fn evaluate_strategy(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<EvaluateQuery>,
) -> Result<Json<EvaluateResponse>, ApiError> {
    let strategy = lookup(&state, &id).await?;
    let response = evaluate_inner(&state, &strategy, query.symbol.as_deref()).await?;
    Ok(Json(response))
}

/// Dry-run a strategy supplied in the request, without saving it first.
pub async fn evaluate_draft(
    State(state): State<Arc<AppState>>,
    Json(strategy): Json<Strategy>,
) -> Result<Json<EvaluateResponse>, ApiError> {
    let response = evaluate_inner(&state, &strategy, None).await?;
    Ok(Json(response))
}

#[derive(Debug, Serialize)]
pub struct ExecuteResponse {
    pub evaluation: EvaluateResponse,
    /// Absent when the decision produced no order.
    pub order: Option<aureon_paper_trading::PaperOrder>,
    pub account: Option<aureon_paper_trading::PaperAccount>,
    /// Set when an order was wanted but could not be filled.
    pub execution_error: Option<String>,
}

/// Evaluate and, if the decision wants an order, fill it.
pub async fn execute_strategy(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<EvaluateQuery>,
) -> Result<Json<ExecuteResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    require_api_key(&headers, &state)?;

    let strategy = lookup(&state, &id).await?;
    if !strategy.enabled {
        return Err(ApiError::BadRequest(
            "this strategy is switched off; enable it before running it".to_string(),
        ));
    }

    let evaluation = evaluate_inner(&state, &strategy, query.symbol.as_deref()).await?;

    let Some(intent) = evaluation.decision.order else {
        return Ok(Json(ExecuteResponse {
            evaluation,
            order: None,
            account: None,
            execution_error: None,
        }));
    };

    let instrument = resolve_instrument(&strategy, query.symbol.as_deref())?;
    let mut account = load_paper_account(&state).await?;

    let result = PaperTradingEngine::place_order(
        &mut account,
        OrderRequest {
            instrument,
            side: intent.side,
            order_type: aureon_core::OrderType::Market,
            quantity: Some(intent.quantity),
            notional: None,
            mark_price: evaluation.price,
            // Recorded as an automated fill so the trade log separates bot
            // activity from the user's own clicks.
            source: OrderSource::AiSignal,
        },
        state.trading_mode,
    );

    match result {
        Ok(receipt) => {
            save_paper_account(&state, &account).await?;
            Ok(Json(ExecuteResponse {
                evaluation,
                order: Some(receipt.order),
                account: Some(account),
                execution_error: None,
            }))
        }
        Err(error) => Ok(Json(ExecuteResponse {
            evaluation,
            order: None,
            account: None,
            execution_error: Some(error.to_string()),
        })),
    }
}

// ------------------------------------------------------------------ helpers

async fn lookup(state: &Arc<AppState>, id: &str) -> Result<Strategy, ApiError> {
    if let Some(strategy) = state.strategies.lock().await.get(id) {
        return Ok(strategy.clone());
    }
    presets::all()
        .into_iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| ApiError::BadRequest(format!("no strategy with id {id}")))
}

fn resolve_instrument(
    strategy: &Strategy,
    symbol: Option<&str>,
) -> Result<aureon_core::InstrumentId, ApiError> {
    let entry = match symbol {
        Some(symbol) => strategy
            .instruments
            .iter()
            .find(|item| item.symbol.eq_ignore_ascii_case(symbol))
            .ok_or_else(|| {
                ApiError::BadRequest(format!(
                    "{symbol} is not one of this strategy's instruments"
                ))
            })?,
        None => strategy
            .instruments
            .first()
            .ok_or_else(|| ApiError::BadRequest("strategy has no instruments".to_string()))?,
    };

    let asset_class = entry
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    build_instrument(&entry.symbol, asset_class, entry.exchange.as_deref())
}

async fn evaluate_inner(
    state: &Arc<AppState>,
    strategy: &Strategy,
    symbol: Option<&str>,
) -> Result<EvaluateResponse, ApiError> {
    let instrument = resolve_instrument(strategy, symbol)?;
    let timeframe: Timeframe = strategy.timeframe;

    // Load enough history for the deepest indicator, plus headroom so the
    // series does not sit exactly on the minimum.
    let needed = strategy.required_history().clamp(30, 480);
    let limit = (needed + 40).min(500);
    let request = historical_request(instrument.clone(), timeframe, limit)?;
    let (_, candles) = load_candles(state, request).await?;

    if candles.is_empty() {
        return Err(ApiError::ServiceUnavailable(format!(
            "no price history available for {}",
            instrument.symbol
        )));
    }

    let price = load_quote(state, instrument.clone())
        .await
        .ok()
        .map(|(_, quote)| decimal_to_f64(&quote.last_price))
        .filter(|price| *price > 0.0)
        .unwrap_or_else(|| {
            candles
                .last()
                .map(|candle| decimal_to_f64(&candle.close))
                .unwrap_or(0.0)
        });

    // The AI view the rules can consult.
    let horizon_minutes = (timeframe.bar_duration().num_minutes().max(1) as u32) * 5;
    let ensemble = PortfolioEngine::analyze_with_comparison(
        instrument.clone(),
        candles.clone(),
        horizon_minutes,
    );
    let decision = &ensemble.decision;
    let ai = AiSnapshot {
        signal: decision.prediction.signal,
        confidence: decision.prediction.confidence_score,
        expected_return: decimal_to_f64(&decision.prediction.expected_return),
        regime: format!("{:?}", decision.regime.label).to_lowercase(),
        risk_allows_trade: decision.risk.allow_trade,
    };

    // News is best-effort: a dead feed must not stop a bot from evaluating.
    let news_sentiment = load_news_briefing(state, &instrument, "en", 8)
        .await
        .signal
        .bias
        .into();

    let account = load_paper_account(state).await?;
    let position = account
        .position(&instrument.symbol)
        .map(|position| PositionSnapshot {
            quantity: position.quantity,
            average_price: position.average_price,
            unrealized_pnl_pct: position.unrealized_pnl_pct,
        });

    let calendar =
        MarketCalendar::for_instrument(instrument.asset_class, instrument.exchange.as_deref());
    let market_open = calendar.is_open(chrono::Utc::now());

    // Fills recorded today, so the daily trade guard has something to count.
    let today = chrono::Utc::now().date_naive();
    let trades_today = account
        .orders
        .iter()
        .filter(|order| order.created_at.date_naive() == today)
        .count() as u32;

    // Without a stored daily opening balance, the first equity sample of the
    // day is the closest honest stand-in.
    let day_start_equity = account
        .equity_history
        .iter()
        .find(|point| point.timestamp.date_naive() == today)
        .map(|point| point.equity)
        .unwrap_or(account.total_equity);

    let context = EvaluationContext {
        candles: &candles,
        price,
        cash: account.cash,
        equity: account.total_equity,
        day_start_equity,
        position,
        ai: Some(ai.clone()),
        news_sentiment,
        market_open,
        trades_today,
    };

    let strategy_decision = StrategyEngine::evaluate(strategy, &context);

    Ok(EvaluateResponse {
        strategy_id: strategy.id.clone(),
        strategy_name: strategy.name.clone(),
        symbol: instrument.symbol,
        price,
        market_open,
        candles_used: candles.len(),
        decision: strategy_decision,
        ai: Some(ai),
        news_sentiment,
    })
}
