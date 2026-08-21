pub mod analysis;
pub mod backtest;
pub mod health;
pub mod instruments;
pub mod market;
pub mod meta;
pub mod paper_trading;

use crate::state::AppState;
use axum::{
    routing::{get, post},
    Router,
};
use std::sync::Arc;

pub fn create_routes(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/api/v1/health", get(health::health_check))
        .route("/api/v1/meta", get(meta::get_meta))
        .route("/api/v1/market/quote", get(market::get_quote))
        .route("/api/v1/market/quotes", get(market::get_quotes))
        .route("/api/v1/market/candles", get(market::get_candles))
        .route("/api/v1/market/sync", post(market::sync_candles))
        .route("/api/v1/market/sync/bulk", post(market::bulk_sync_candles))
        .route("/api/v1/market/sync/history", get(market::get_sync_history))
        .route(
            "/api/v1/market/instruments",
            get(instruments::list_instruments),
        )
        .route(
            "/api/v1/market/instruments/upsert",
            post(instruments::upsert_instrument_universe),
        )
        .route("/api/v1/analysis/signal", post(analysis::generate_signal))
        .route("/api/v1/analysis/preview", get(analysis::preview_signal))
        .route("/api/v1/analysis/compare", get(analysis::preview_signal))
        .route(
            "/api/v1/analysis/history",
            get(analysis::get_signal_history),
        )
        .route("/api/v1/backtests/run", post(backtest::run_backtest))
        .route("/api/v1/backtests/preview", get(backtest::preview_backtest))
        .route(
            "/api/v1/backtests/history",
            get(backtest::get_backtest_history),
        )
        .route(
            "/api/v1/backtests/leaderboard",
            get(backtest::get_backtest_leaderboard),
        )
        .route(
            "/api/v1/backtests/model-compare",
            get(backtest::compare_backtest_models),
        )
        .route(
            "/api/v1/backtests/model-leaderboard",
            get(backtest::get_backtest_model_leaderboard),
        )
        .route("/api/v1/paper-trading/state", get(paper_trading::get_state))
        .route(
            "/api/v1/paper-trading/history",
            get(paper_trading::get_history),
        )
        .route(
            "/api/v1/paper-trading/execute-signal",
            post(paper_trading::execute_signal),
        )
        .route(
            "/api/v1/paper-trading/reset",
            post(paper_trading::reset_state),
        )
        .with_state(state)
}
