//! Financial goals and portfolio projection.
//!
//! Two questions with one answer shape: what is this worth later, and what
//! would it take to reach a number by a date. Both return distributions and
//! both say plainly when the answer is "not safely".

use std::sync::Arc;

use aureon_core::{decimal_to_f64, AssetClass, Timeframe};
use aureon_portfolio::{
    Holding, PeriodicContribution, ProjectionRequest, ProjectionResult, Projector,
};
use aureon_strategy::{FinancialGoal, GoalAssessment, GoalPlanner, Strategy};
use axum::{extract::State, http::HeaderMap, Json};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{
    auth::OptionalAccount,
    error::ApiError,
    security::require_api_key,
    services::{demo_book_for, historical_request, load_candles, load_paper_account},
    state::AppState,
};

/// Trading days used to annualize a volatility estimate.
const TRADING_DAYS_PER_YEAR: f64 = 252.0;

/// Bars of history used to estimate each holding's drift and volatility.
const ESTIMATION_BARS: usize = 250;

#[derive(Debug, Deserialize)]
pub struct ProjectionQuery {
    /// How far ahead to project. Years and months add together.
    #[serde(default)]
    pub years: u32,
    #[serde(default)]
    pub months: u32,
    #[serde(default)]
    pub days: u32,
    /// Money added each month from here on.
    #[serde(default)]
    pub monthly_contribution: Option<f64>,
    /// Simulated paths.
    #[serde(default)]
    pub paths: Option<usize>,
    /// A target to report the odds of reaching.
    #[serde(default)]
    pub target_amount: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct HoldingEstimate {
    pub symbol: String,
    pub market_value: f64,
    /// Annualized drift estimated from recent history.
    pub annual_drift: f64,
    pub annual_volatility: f64,
    pub bars_used: usize,
}

#[derive(Debug, Serialize)]
pub struct ProjectionResponse {
    pub current_value: f64,
    pub cash: f64,
    pub invested_value: f64,
    pub holdings: Vec<HoldingEstimate>,
    pub projection: ProjectionResult,
    /// Odds of finishing at or above `target_amount`, when one was given.
    pub probability_of_reaching_target: Option<f64>,
    pub caveat_en: String,
    pub caveat_ja: String,
}

/// Project the current account forward.
pub async fn project_portfolio(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    axum::extract::Query(query): axum::extract::Query<ProjectionQuery>,
) -> Result<Json<ProjectionResponse>, ApiError> {
    let horizon_days = query.years * 365 + query.months * 30 + query.days;
    let horizon_days = if horizon_days == 0 { 365 } else { horizon_days };
    if horizon_days > 365 * 30 {
        return Err(ApiError::BadRequest(
            "a horizon beyond 30 years is not meaningful".to_string(),
        ));
    }

    let account = load_paper_account(&state, &demo_book_for(&state, &caller)).await?;
    let (holdings, estimates) = estimate_holdings(&state, &account).await?;

    let request = ProjectionRequest {
        holdings,
        cash: account.cash,
        horizon_days,
        paths: query.paths.unwrap_or(4_000).clamp(500, 20_000),
        // Fixed so repeating the request gives the same answer.
        seed: 0x5EED_A11E,
        contribution: query
            .monthly_contribution
            .filter(|amount| *amount > 0.0)
            .map(|amount| PeriodicContribution {
                amount,
                every_days: 30,
            }),
    };

    let (projection, terminal_values) = Projector::project_with_outcomes(&request);
    let probability_of_reaching_target = query
        .target_amount
        .map(|target| projection.probability_of_reaching(target, &terminal_values));

    Ok(Json(ProjectionResponse {
        current_value: account.total_equity,
        cash: account.cash,
        invested_value: account.invested_value(),
        holdings: estimates,
        projection,
        probability_of_reaching_target,
        caveat_en: "Estimated by simulating many paths from each holding's recent drift and \
                    volatility. It is a range of plausible outcomes, not a forecast, and the \
                    real range is wider than any model's."
            .to_string(),
        caveat_ja: "各保有銘柄の直近のドリフトとボラティリティから多数の経路をシミュレーションした\
                    試算です。予測ではなく起こりうる範囲であり、実際の範囲はどのモデルが示すより\
                    も広くなります。"
            .to_string(),
    }))
}

#[derive(Debug, Serialize)]
pub struct GoalResponse {
    pub goal: FinancialGoal,
    pub assessment: GoalAssessment,
    /// The strategy that would pursue it. Disabled when the goal is met,
    /// expired, or out of safe reach.
    pub plan: Strategy,
    /// Odds of reaching the target on the current holdings, when they can be
    /// projected.
    pub probability_of_success: Option<f64>,
}

/// Assess a goal against the current account and produce its plan.
pub async fn assess_goal(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    Json(goal): Json<FinancialGoal>,
) -> Result<Json<GoalResponse>, ApiError> {
    if goal.target_amount <= 0.0 {
        return Err(ApiError::BadRequest(
            "target_amount must be greater than zero".to_string(),
        ));
    }

    let account = load_paper_account(&state, &demo_book_for(&state, &caller)).await?;
    let assessment = GoalPlanner::assess(&goal, account.total_equity, Utc::now());
    let plan = GoalPlanner::plan(&goal, &assessment);

    // Odds of success, simulated on what is actually held today.
    let probability_of_success = if assessment.days_remaining > 0 {
        let (holdings, _) = estimate_holdings(&state, &account).await?;
        let request = ProjectionRequest {
            holdings,
            cash: account.cash,
            horizon_days: assessment.days_remaining.clamp(1, 365 * 30) as u32,
            paths: 4_000,
            seed: 0x5EED_A11E,
            contribution: goal
                .monthly_contribution
                .filter(|a| *a > 0.0)
                .map(|amount| PeriodicContribution {
                    amount,
                    every_days: 30,
                }),
        };
        let (projection, terminals) = Projector::project_with_outcomes(&request);
        Some(projection.probability_of_reaching(goal.target_amount, &terminals))
    } else {
        None
    };

    Ok(Json(GoalResponse {
        goal,
        assessment,
        plan,
        probability_of_success,
    }))
}

#[derive(Debug, Serialize)]
pub struct GoalListResponse {
    pub goals: Vec<FinancialGoal>,
}

pub async fn list_goals(State(state): State<Arc<AppState>>) -> Json<GoalListResponse> {
    Json(GoalListResponse {
        goals: state.goals.lock().await.values().cloned().collect(),
    })
}

pub async fn save_goal(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    headers: HeaderMap,
    Json(goal): Json<FinancialGoal>,
) -> Result<Json<GoalResponse>, ApiError> {
    require_api_key(&headers, &state)?;

    if goal.target_amount <= 0.0 {
        return Err(ApiError::BadRequest(
            "target_amount must be greater than zero".to_string(),
        ));
    }
    if goal.id.trim().is_empty() {
        return Err(ApiError::BadRequest("goal id is required".to_string()));
    }

    state
        .goals
        .lock()
        .await
        .insert(goal.id.clone(), goal.clone());

    assess_goal(State(state), caller, Json(goal)).await
}

// ------------------------------------------------------------------ helpers

/// Estimate each holding's drift and volatility from its own recent history.
///
/// Using the instrument's realized behaviour rather than a blanket assumption
/// is what makes a projection of a concentrated crypto account look different
/// from one holding an index fund.
async fn estimate_holdings(
    state: &Arc<AppState>,
    account: &aureon_paper_trading::PaperAccount,
) -> Result<(Vec<Holding>, Vec<HoldingEstimate>), ApiError> {
    let mut holdings = Vec::new();
    let mut estimates = Vec::new();

    for position in &account.positions {
        let market_value = position.market_value;
        if market_value.abs() <= f64::EPSILON {
            continue;
        }

        let instrument = position.instrument.clone();
        let request = historical_request(instrument.clone(), Timeframe::D1, ESTIMATION_BARS)?;

        // A holding whose history will not load still belongs in the
        // projection; it just gets broad-market assumptions instead.
        let (annual_drift, annual_volatility, bars_used) = match load_candles(state, request).await
        {
            Ok((_, candles)) if candles.len() >= 30 => {
                let closes: Vec<f64> = candles
                    .iter()
                    .map(|candle| decimal_to_f64(&candle.close))
                    .collect();
                let returns: Vec<f64> = closes
                    .windows(2)
                    .filter(|pair| pair[0] > 0.0 && pair[1] > 0.0)
                    .map(|pair| (pair[1] / pair[0]).ln())
                    .collect();

                let mean = returns.iter().sum::<f64>() / returns.len() as f64;
                let variance = returns
                    .iter()
                    .map(|value| (value - mean).powi(2))
                    .sum::<f64>()
                    / returns.len().max(2) as f64;
                let daily_vol = variance.sqrt();

                // Clamp the drift hard. A stock that happened to triple in the
                // sample would otherwise be projected forward as though it
                // does that every year, which is exactly how these tools end
                // up lying.
                let annual_drift = (mean * TRADING_DAYS_PER_YEAR).clamp(-0.30, 0.20);
                let annual_volatility = (daily_vol * TRADING_DAYS_PER_YEAR.sqrt()).clamp(0.05, 2.0);
                (annual_drift, annual_volatility, candles.len())
            }
            _ => (0.06, 0.20, 0),
        };

        let beta = match instrument.asset_class {
            // Crypto is its own risk factor, and a broadly higher one.
            AssetClass::Crypto => 1.2,
            AssetClass::Forex | AssetClass::Commodity => 0.4,
            _ => 1.0,
        };

        holdings.push(Holding {
            symbol: instrument.symbol.clone(),
            market_value,
            annual_drift,
            annual_volatility,
            beta,
        });
        estimates.push(HoldingEstimate {
            symbol: instrument.symbol.clone(),
            market_value,
            annual_drift,
            annual_volatility,
            bars_used,
        });
    }

    Ok((holdings, estimates))
}
