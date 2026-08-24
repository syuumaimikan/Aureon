use std::sync::Arc;

use aureon_core::{AssetClass, Timeframe};
use aureon_news::{NewsIntelligence, NewsItem};
use aureon_portfolio::PortfolioEngine;
use axum::{extract::State, Json};
use serde::Serialize;

use crate::{
    error::ApiError,
    services::{build_instrument, historical_request, load_candles},
    state::AppState,
};

#[derive(Debug, Clone, Serialize)]
pub struct DashboardOpportunity {
    pub symbol: String,
    pub asset_class: String,
    pub signal: String,
    pub expected_return: String,
    pub confidence: f64,
    pub risk_score: f64,
    pub why: String,
}

#[derive(Debug, Serialize)]
pub struct DashboardOutlookResponse {
    pub generated_at: chrono::DateTime<chrono::Utc>,
    pub portfolio_value: f64,
    pub todays_change: f64,
    pub market_outlook: String,
    pub market_risk: f64,
    pub top_opportunities: Vec<DashboardOpportunity>,
    pub active_predictions: Vec<DashboardOpportunity>,
    pub recent_news: Vec<NewsItem>,
}

struct WatchItem {
    symbol: &'static str,
    asset_class: &'static str,
    exchange: Option<&'static str>,
    timeframe: &'static str,
}

const WATCHLIST: [WatchItem; 3] = [
    WatchItem {
        symbol: "BTCUSD",
        asset_class: "crypto",
        exchange: None,
        timeframe: "m5",
    },
    WatchItem {
        symbol: "AAPL",
        asset_class: "stock",
        exchange: Some("NASDAQ"),
        timeframe: "d1",
    },
    WatchItem {
        symbol: "7203",
        asset_class: "stock",
        exchange: Some("TSE"),
        timeframe: "d1",
    },
];

pub async fn get_outlook(
    State(state): State<Arc<AppState>>,
) -> Result<Json<DashboardOutlookResponse>, ApiError> {
    let account = state.paper_account.lock().await.clone();
    let portfolio_value = if account.total_equity > 0.0 {
        account.total_equity
    } else {
        account.cash
    };
    let baseline = account
        .equity_history
        .first()
        .map(|point| point.equity)
        .unwrap_or(100_000.0);
    let todays_change = if baseline.abs() < f64::EPSILON {
        0.0
    } else {
        (portfolio_value - baseline) / baseline
    };

    let mut active_predictions = Vec::new();
    for item in WATCHLIST {
        let Ok(asset_class) = item.asset_class.parse::<AssetClass>() else {
            continue;
        };
        let Ok(timeframe) = item.timeframe.parse::<Timeframe>() else {
            continue;
        };
        let Ok(instrument) = build_instrument(item.symbol, asset_class, item.exchange) else {
            continue;
        };
        let Ok(request) = historical_request(instrument.clone(), timeframe, 64) else {
            continue;
        };
        let Ok((_, candles)) = load_candles(&state, request).await else {
            continue;
        };
        if candles.len() < 8 {
            continue;
        }
        let decision = PortfolioEngine::analyze(instrument, candles, 60);
        active_predictions.push(DashboardOpportunity {
            symbol: item.symbol.to_string(),
            asset_class: item.asset_class.to_string(),
            signal: format!("{:?}", decision.prediction.signal),
            expected_return: decision.prediction.expected_return.to_string(),
            confidence: decision.prediction.confidence_score,
            risk_score: decision.risk.risk_score,
            why: decision.explanation.summary,
        });
    }

    let market_risk = if active_predictions.is_empty() {
        0.5
    } else {
        active_predictions
            .iter()
            .map(|item| item.risk_score)
            .sum::<f64>()
            / active_predictions.len() as f64
    };

    let bullish = active_predictions
        .iter()
        .filter(|item| item.signal.to_ascii_lowercase().contains("buy"))
        .count();
    let bearish = active_predictions
        .iter()
        .filter(|item| item.signal.to_ascii_lowercase().contains("sell"))
        .count();
    let market_outlook = if bullish > bearish {
        "bullish".to_string()
    } else if bearish > bullish {
        "bearish".to_string()
    } else {
        "neutral".to_string()
    };

    let mut top_opportunities = active_predictions.clone();
    top_opportunities.sort_by(|left, right| {
        right
            .confidence
            .partial_cmp(&left.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    top_opportunities.truncate(3);

    Ok(Json(DashboardOutlookResponse {
        generated_at: chrono::Utc::now(),
        portfolio_value,
        todays_change,
        market_outlook,
        market_risk,
        top_opportunities,
        active_predictions,
        recent_news: NewsIntelligence::briefing(5),
    }))
}
