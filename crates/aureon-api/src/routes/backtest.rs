use std::{cmp::Ordering, sync::Arc};

use aureon_backtest::{
    buy_and_hold_return, composite_score, BacktestEngine, BacktestModelComparison, BacktestResult,
};
use aureon_core::{AssetClass, InstrumentId, Timeframe};
use aureon_market::MarketInstrument;
use aureon_prediction::PredictionModelKey;
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use tracing::warn;
use uuid::Uuid;

use crate::{
    error::ApiError,
    services::{
        build_instrument, historical_request, load_active_instruments, load_candles,
        load_recent_backtest_runs, record_backtest_run,
    },
    state::AppState,
};

#[derive(Debug, Deserialize, Clone)]
pub struct BacktestRequest {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub exchange: Option<String>,
    pub limit: Option<usize>,
    pub horizon_minutes: Option<u32>,
    pub model: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct BacktestResponse {
    pub source: String,
    pub candle_count: usize,
    pub model: String,
    pub result: BacktestResult,
}

#[derive(Debug, Deserialize)]
pub struct BacktestHistoryQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct BacktestHistoryResponse {
    pub count: usize,
    pub runs: Vec<aureon_data::BacktestRunRecord>,
}

#[derive(Debug, Deserialize)]
pub struct BacktestLeaderboardQuery {
    pub asset_class: Option<String>,
    pub exchange: Option<String>,
    pub timeframe: Option<String>,
    pub limit: Option<usize>,
    pub horizon_minutes: Option<u32>,
    pub max_symbols: Option<usize>,
    pub sort_by: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct BacktestLeaderboardResponse {
    pub generated_at: chrono::DateTime<chrono::Utc>,
    pub sort_by: String,
    pub model: String,
    pub count: usize,
    pub items: Vec<BacktestLeaderboardEntry>,
}

#[derive(Debug, Serialize)]
pub struct BacktestLeaderboardEntry {
    pub rank: usize,
    pub instrument: InstrumentId,
    pub display_name: String,
    pub source: String,
    pub model: String,
    pub candle_count: usize,
    pub benchmark_return: f64,
    pub excess_return: f64,
    pub score: f64,
    pub result: BacktestResult,
}

#[derive(Debug, Deserialize)]
pub struct BacktestModelCompareQuery {
    pub symbol: String,
    pub asset_class: String,
    pub timeframe: String,
    pub exchange: Option<String>,
    pub limit: Option<usize>,
    pub horizon_minutes: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct BacktestModelCompareResponse {
    pub source: String,
    pub candle_count: usize,
    pub comparison: BacktestModelComparison,
}

#[derive(Debug, Serialize)]
pub struct BacktestModelLeaderboardResponse {
    pub generated_at: chrono::DateTime<chrono::Utc>,
    pub sort_by: String,
    pub count: usize,
    pub items: Vec<BacktestModelLeaderboardEntry>,
}

#[derive(Debug, Serialize)]
pub struct BacktestModelLeaderboardEntry {
    pub rank: usize,
    pub instrument: InstrumentId,
    pub display_name: String,
    pub source: String,
    pub candle_count: usize,
    pub model: String,
    pub benchmark_return: f64,
    pub excess_return: f64,
    pub score: f64,
    pub result: BacktestResult,
}

#[derive(Debug, Clone, Copy)]
enum BacktestLeaderboardSort {
    Score,
    TotalReturn,
    DirectionalAccuracy,
    ProfitFactor,
    SignalCoverage,
    MaxDrawdown,
    WinRate,
}

impl BacktestLeaderboardSort {
    fn parse(value: Option<&str>) -> Self {
        match value
            .unwrap_or("score")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "total_return" | "return" => Self::TotalReturn,
            "directional_accuracy" | "accuracy" => Self::DirectionalAccuracy,
            "profit_factor" => Self::ProfitFactor,
            "signal_coverage" | "coverage" => Self::SignalCoverage,
            "max_drawdown" | "drawdown" => Self::MaxDrawdown,
            "win_rate" => Self::WinRate,
            _ => Self::Score,
        }
    }

    fn as_str(&self) -> &'static str {
        match self {
            Self::Score => "score",
            Self::TotalReturn => "total_return",
            Self::DirectionalAccuracy => "directional_accuracy",
            Self::ProfitFactor => "profit_factor",
            Self::SignalCoverage => "signal_coverage",
            Self::MaxDrawdown => "max_drawdown",
            Self::WinRate => "win_rate",
        }
    }
}

pub async fn run_backtest(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BacktestRequest>,
) -> Result<Json<BacktestResponse>, ApiError> {
    let (instrument, timeframe, source, candles, result, response) =
        build_backtest_response(&state, &payload).await?;

    record_backtest_run(
        &state,
        aureon_data::BacktestRunRecord {
            id: Uuid::new_v4(),
            instrument,
            timeframe: timeframe.to_string(),
            horizon_minutes: payload.horizon_minutes.unwrap_or(60) as i32,
            candle_count: candles.len() as i32,
            source,
            result,
            created_at: chrono::Utc::now(),
        },
    )
    .await?;

    Ok(Json(response))
}

pub async fn preview_backtest(
    State(state): State<Arc<AppState>>,
    Query(query): Query<BacktestRequest>,
) -> Result<Json<BacktestResponse>, ApiError> {
    let (_, _, _, _, _, response) = build_backtest_response(&state, &query).await?;
    Ok(Json(response))
}

pub async fn get_backtest_history(
    State(state): State<Arc<AppState>>,
    Query(query): Query<BacktestHistoryQuery>,
) -> Result<Json<BacktestHistoryResponse>, ApiError> {
    let runs = load_recent_backtest_runs(&state, query.limit.unwrap_or(20)).await?;
    Ok(Json(BacktestHistoryResponse {
        count: runs.len(),
        runs,
    }))
}

pub async fn get_backtest_leaderboard(
    State(state): State<Arc<AppState>>,
    Query(query): Query<BacktestLeaderboardQuery>,
) -> Result<Json<BacktestLeaderboardResponse>, ApiError> {
    let timeframe = parse_timeframe(query.timeframe.as_deref())?;
    let candle_limit = query.limit.unwrap_or(90);
    let horizon_minutes = query
        .horizon_minutes
        .unwrap_or(default_horizon_minutes(timeframe));
    let max_symbols = query.max_symbols.unwrap_or(8).clamp(1, 20);
    let sort_by = BacktestLeaderboardSort::parse(query.sort_by.as_deref());
    let model_key = parse_model_key(query.model.as_deref())?;

    let selected = load_filtered_instruments(&state, &query, max_symbols).await?;
    let mut tasks = JoinSet::new();
    for instrument in selected {
        let state = state.clone();
        tasks.spawn(async move {
            build_leaderboard_entry(
                state,
                instrument,
                timeframe,
                candle_limit,
                horizon_minutes,
                model_key,
            )
            .await
        });
    }

    let mut items = Vec::new();
    while let Some(join_result) = tasks.join_next().await {
        match join_result {
            Ok(Ok(entry)) => items.push(entry),
            Ok(Err(error)) => warn!(error = ?error, "leaderboard instrument evaluation failed"),
            Err(error) => warn!(error = %error, "leaderboard task join failed"),
        }
    }

    if items.is_empty() {
        return Err(ApiError::ServiceUnavailable(
            "no leaderboard entries could be evaluated".to_string(),
        ));
    }

    sort_leaderboard_entries(&mut items, sort_by);
    for (index, item) in items.iter_mut().enumerate() {
        item.rank = index + 1;
    }

    Ok(Json(BacktestLeaderboardResponse {
        generated_at: chrono::Utc::now(),
        sort_by: sort_by.as_str().to_string(),
        model: model_key.to_string(),
        count: items.len(),
        items,
    }))
}

pub async fn compare_backtest_models(
    State(state): State<Arc<AppState>>,
    Query(query): Query<BacktestModelCompareQuery>,
) -> Result<Json<BacktestModelCompareResponse>, ApiError> {
    let asset_class = query
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = parse_timeframe(Some(&query.timeframe))?;
    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;
    let request = historical_request(instrument.clone(), timeframe, query.limit.unwrap_or(90))?;
    let (source, candles) = load_candles(&state, request).await?;
    let comparison = BacktestEngine::compare_models(
        instrument,
        &candles,
        query
            .horizon_minutes
            .unwrap_or(default_horizon_minutes(timeframe)),
    );

    Ok(Json(BacktestModelCompareResponse {
        source,
        candle_count: candles.len(),
        comparison,
    }))
}

pub async fn get_backtest_model_leaderboard(
    State(state): State<Arc<AppState>>,
    Query(query): Query<BacktestLeaderboardQuery>,
) -> Result<Json<BacktestModelLeaderboardResponse>, ApiError> {
    let timeframe = parse_timeframe(query.timeframe.as_deref())?;
    let candle_limit = query.limit.unwrap_or(90);
    let horizon_minutes = query
        .horizon_minutes
        .unwrap_or(default_horizon_minutes(timeframe));
    let max_symbols = query.max_symbols.unwrap_or(8).clamp(1, 20);
    let sort_by = BacktestLeaderboardSort::parse(query.sort_by.as_deref());

    let selected = load_filtered_instruments(&state, &query, max_symbols).await?;
    let mut tasks = JoinSet::new();
    for instrument in selected {
        let state = state.clone();
        tasks.spawn(async move {
            build_model_leaderboard_entries(
                state,
                instrument,
                timeframe,
                candle_limit,
                horizon_minutes,
            )
            .await
        });
    }

    let mut items = Vec::new();
    while let Some(join_result) = tasks.join_next().await {
        match join_result {
            Ok(Ok(mut entries)) => items.append(&mut entries),
            Ok(Err(error)) => warn!(error = ?error, "model leaderboard evaluation failed"),
            Err(error) => warn!(error = %error, "model leaderboard task join failed"),
        }
    }

    if items.is_empty() {
        return Err(ApiError::ServiceUnavailable(
            "no model leaderboard entries could be evaluated".to_string(),
        ));
    }

    sort_model_leaderboard_entries(&mut items, sort_by);
    for (index, item) in items.iter_mut().enumerate() {
        item.rank = index + 1;
    }

    Ok(Json(BacktestModelLeaderboardResponse {
        generated_at: chrono::Utc::now(),
        sort_by: sort_by.as_str().to_string(),
        count: items.len(),
        items,
    }))
}

async fn build_backtest_response(
    state: &Arc<AppState>,
    payload: &BacktestRequest,
) -> Result<
    (
        InstrumentId,
        Timeframe,
        String,
        Vec<aureon_core::Candle>,
        BacktestResult,
        BacktestResponse,
    ),
    ApiError,
> {
    let asset_class = payload
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = parse_timeframe(Some(&payload.timeframe))?;
    let instrument = build_instrument(&payload.symbol, asset_class, payload.exchange.as_deref())?;
    let model_key = parse_model_key(payload.model.as_deref())?;
    let (source, candles, result) = build_backtest_snapshot(
        state,
        instrument.clone(),
        timeframe,
        payload.limit.unwrap_or(128),
        payload
            .horizon_minutes
            .unwrap_or(default_horizon_minutes(timeframe)),
        model_key,
    )
    .await?;

    let source_with_model = format!("{}:{}", source, model_key);
    let response = BacktestResponse {
        source: source_with_model.clone(),
        candle_count: candles.len(),
        model: model_key.to_string(),
        result: result.clone(),
    };

    Ok((
        instrument,
        timeframe,
        source_with_model,
        candles,
        result,
        response,
    ))
}

async fn build_backtest_snapshot(
    state: &Arc<AppState>,
    instrument: InstrumentId,
    timeframe: Timeframe,
    candle_limit: usize,
    horizon_minutes: u32,
    model_key: PredictionModelKey,
) -> Result<(String, Vec<aureon_core::Candle>, BacktestResult), ApiError> {
    let request = historical_request(instrument.clone(), timeframe, candle_limit)?;
    let (source, candles) = load_candles(state, request).await?;
    let result = BacktestEngine::run_with_model(instrument, &candles, horizon_minutes, model_key);
    Ok((source, candles, result))
}

async fn build_leaderboard_entry(
    state: Arc<AppState>,
    instrument: MarketInstrument,
    timeframe: Timeframe,
    candle_limit: usize,
    horizon_minutes: u32,
    model_key: PredictionModelKey,
) -> Result<BacktestLeaderboardEntry, ApiError> {
    let (source, candles, result) = build_backtest_snapshot(
        &state,
        instrument.id.clone(),
        timeframe,
        candle_limit,
        horizon_minutes,
        model_key,
    )
    .await?;

    let benchmark_return = buy_and_hold_return(&candles);
    let excess_return = result.total_return - benchmark_return;
    let score = composite_score(&result, benchmark_return);

    Ok(BacktestLeaderboardEntry {
        rank: 0,
        instrument: instrument.id,
        display_name: instrument.display_name,
        source,
        model: model_key.to_string(),
        candle_count: candles.len(),
        benchmark_return,
        excess_return,
        score,
        result,
    })
}

async fn build_model_leaderboard_entries(
    state: Arc<AppState>,
    instrument: MarketInstrument,
    timeframe: Timeframe,
    candle_limit: usize,
    horizon_minutes: u32,
) -> Result<Vec<BacktestModelLeaderboardEntry>, ApiError> {
    let request = historical_request(instrument.id.clone(), timeframe, candle_limit)?;
    let (source, candles) = load_candles(&state, request).await?;
    let benchmark_return = buy_and_hold_return(&candles);
    let comparison =
        BacktestEngine::compare_models(instrument.id.clone(), &candles, horizon_minutes);

    Ok(comparison
        .models
        .into_iter()
        .map(|model| BacktestModelLeaderboardEntry {
            rank: 0,
            instrument: instrument.id.clone(),
            display_name: instrument.display_name.clone(),
            source: source.clone(),
            candle_count: candles.len(),
            model: model.model_key,
            benchmark_return,
            excess_return: model.excess_return,
            score: model.score,
            result: model.result,
        })
        .collect())
}

async fn load_filtered_instruments(
    state: &Arc<AppState>,
    query: &BacktestLeaderboardQuery,
    max_symbols: usize,
) -> Result<Vec<MarketInstrument>, ApiError> {
    let asset_class_filter = query
        .asset_class
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            value
                .parse::<AssetClass>()
                .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))
        })
        .transpose()?;
    let exchange_filter = query
        .exchange
        .as_deref()
        .map(|value| value.trim().to_ascii_uppercase())
        .filter(|value| !value.is_empty());

    let (_, instruments) = load_active_instruments(state).await?;
    let selected = instruments
        .into_iter()
        .filter(|instrument| {
            asset_class_filter
                .map(|asset_class| instrument.id.asset_class == asset_class)
                .unwrap_or(true)
        })
        .filter(|instrument| {
            exchange_filter.as_ref().map_or(true, |exchange| {
                instrument
                    .id
                    .exchange
                    .as_deref()
                    .map(|value| value.eq_ignore_ascii_case(exchange))
                    .unwrap_or(false)
            })
        })
        .take(max_symbols)
        .collect::<Vec<_>>();

    if selected.is_empty() {
        return Err(ApiError::BadRequest(
            "no instruments matched the requested leaderboard filters".to_string(),
        ));
    }

    Ok(selected)
}

fn parse_timeframe(value: Option<&str>) -> Result<Timeframe, ApiError> {
    value
        .unwrap_or("d1")
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))
}

fn parse_model_key(value: Option<&str>) -> Result<PredictionModelKey, ApiError> {
    value
        .unwrap_or("ensemble-v1")
        .parse::<PredictionModelKey>()
        .map_err(|_| ApiError::BadRequest("model is invalid".to_string()))
}

fn default_horizon_minutes(timeframe: Timeframe) -> u32 {
    match timeframe {
        Timeframe::M1 => 15,
        Timeframe::M5 => 60,
        Timeframe::M15 => 240,
        Timeframe::H1 => 1440,
        Timeframe::H4 => 5760,
        Timeframe::D1 => 1440,
        Timeframe::W1 => 10080,
    }
}

fn sort_leaderboard_entries(
    items: &mut [BacktestLeaderboardEntry],
    sort_by: BacktestLeaderboardSort,
) {
    items.sort_by(|left, right| {
        let ordering = match sort_by {
            BacktestLeaderboardSort::Score => compare_desc(left.score, right.score),
            BacktestLeaderboardSort::TotalReturn => {
                compare_desc(left.result.total_return, right.result.total_return)
            }
            BacktestLeaderboardSort::DirectionalAccuracy => compare_desc(
                left.result.directional_accuracy,
                right.result.directional_accuracy,
            ),
            BacktestLeaderboardSort::ProfitFactor => {
                compare_desc(left.result.profit_factor, right.result.profit_factor)
            }
            BacktestLeaderboardSort::SignalCoverage => {
                compare_desc(left.result.signal_coverage, right.result.signal_coverage)
            }
            BacktestLeaderboardSort::MaxDrawdown => compare_asc(
                left.result.max_drawdown.abs(),
                right.result.max_drawdown.abs(),
            ),
            BacktestLeaderboardSort::WinRate => {
                compare_desc(left.result.win_rate, right.result.win_rate)
            }
        };

        if ordering == Ordering::Equal {
            compare_desc(left.score, right.score)
        } else {
            ordering
        }
    });
}

fn sort_model_leaderboard_entries(
    items: &mut [BacktestModelLeaderboardEntry],
    sort_by: BacktestLeaderboardSort,
) {
    items.sort_by(|left, right| {
        let ordering = match sort_by {
            BacktestLeaderboardSort::Score => compare_desc(left.score, right.score),
            BacktestLeaderboardSort::TotalReturn => {
                compare_desc(left.result.total_return, right.result.total_return)
            }
            BacktestLeaderboardSort::DirectionalAccuracy => compare_desc(
                left.result.directional_accuracy,
                right.result.directional_accuracy,
            ),
            BacktestLeaderboardSort::ProfitFactor => {
                compare_desc(left.result.profit_factor, right.result.profit_factor)
            }
            BacktestLeaderboardSort::SignalCoverage => {
                compare_desc(left.result.signal_coverage, right.result.signal_coverage)
            }
            BacktestLeaderboardSort::MaxDrawdown => compare_asc(
                left.result.max_drawdown.abs(),
                right.result.max_drawdown.abs(),
            ),
            BacktestLeaderboardSort::WinRate => {
                compare_desc(left.result.win_rate, right.result.win_rate)
            }
        };

        if ordering == Ordering::Equal {
            compare_desc(left.score, right.score)
        } else {
            ordering
        }
    });
}

fn compare_desc(left: f64, right: f64) -> Ordering {
    right.partial_cmp(&left).unwrap_or(Ordering::Equal)
}

fn compare_asc(left: f64, right: f64) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}
