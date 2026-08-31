pub mod accounts;
pub mod analysis;
pub mod arena;
pub mod assistant;
pub mod backtest;
pub mod calendar;
pub mod dashboard;
pub mod demo;
pub mod exchanges;
pub mod forecast;
pub mod goals;
pub mod health;
pub mod holdings;
pub mod indicators;
pub mod instruments;
pub mod market;
pub mod meta;
pub mod models;
pub mod news;
pub mod optimise;
pub mod paper_trading;
pub mod plugins;
pub mod risk;
pub mod scorecard;
pub mod screener;
pub mod search;
pub mod strategies;
pub mod stream;
pub mod tax;
pub mod trading;

use crate::state::AppState;
use axum::{
    routing::{delete, get, post, put},
    Router,
};
use std::sync::Arc;

pub fn create_routes(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/api/v1/health", get(health::health_check))
        .route("/api/v1/meta", get(meta::get_meta))
        // Market data
        .route("/api/v1/market/quote", get(market::get_quote))
        .route("/api/v1/market/quotes", get(market::get_quotes))
        .route("/api/v1/market/candles", get(market::get_candles))
        .route("/api/v1/market/indicators", get(indicators::get_indicators))
        .route("/api/v1/market/search", get(search::search_symbols))
        .route("/api/v1/market/catalog", get(search::get_catalog))
        .route("/api/v1/market/status", get(calendar::get_market_status))
        .route("/api/v1/market/board", get(calendar::get_market_board))
        .route("/api/v1/market/holidays", get(calendar::get_holidays))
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
        // Prediction
        .route("/api/v1/predictions/forecast", get(forecast::get_forecast))
        .route("/api/v1/predictions/models", get(models::list_models))
        .route("/api/v1/analysis/signal", post(analysis::generate_signal))
        .route("/api/v1/analysis/preview", get(analysis::preview_signal))
        .route("/api/v1/analysis/compare", get(analysis::preview_signal))
        .route(
            "/api/v1/analysis/history",
            get(analysis::get_signal_history),
        )
        // News and social
        .route("/api/v1/news", get(news::get_news))
        .route("/api/v1/news/briefing", get(news::get_briefing))
        .route("/api/v1/news/wire", get(news::get_wire))
        // Dashboard
        .route("/api/v1/dashboard/outlook", get(dashboard::get_outlook))
        // Backtesting
        .route("/api/v1/arena", get(arena::run_arena))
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
        // Accounts
        .route("/api/v1/auth/register", post(accounts::register))
        .route("/api/v1/auth/login", post(accounts::login))
        .route("/api/v1/auth/logout", post(accounts::logout))
        .route("/api/v1/auth/me", get(accounts::me))
        .route("/api/v1/auth/password", post(accounts::change_password))
        .route("/api/v1/auth/sessions", get(accounts::list_sessions))
        .route(
            "/api/v1/auth/sessions/:id",
            delete(accounts::revoke_session),
        )
        .route("/api/v1/account/settings", get(accounts::get_settings))
        .route("/api/v1/account/settings", put(accounts::update_settings))
        .route("/api/v1/account/lists", get(accounts::get_lists))
        .route("/api/v1/account/favorites", post(accounts::add_favorite))
        .route(
            "/api/v1/account/favorites/remove",
            post(accounts::remove_favorite),
        )
        .route(
            "/api/v1/account/watchlist",
            post(accounts::add_to_watchlist),
        )
        .route(
            "/api/v1/account/watchlist/remove",
            post(accounts::remove_from_watchlist),
        )
        .route("/api/v1/account/alerts", get(accounts::list_alerts))
        .route("/api/v1/account/alerts/scan", post(accounts::scan_alerts))
        .route(
            "/api/v1/account/alerts/read-all",
            post(accounts::mark_all_alerts_read),
        )
        // Push notification devices.
        .route("/api/v1/push/key", get(accounts::push_key))
        .route("/api/v1/push/devices", get(accounts::list_push_devices))
        .route("/api/v1/push/subscribe", post(accounts::subscribe_push))
        .route("/api/v1/push/unsubscribe", post(accounts::unsubscribe_push))
        .route(
            "/api/v1/account/alerts/:id/read",
            post(accounts::mark_alert_read),
        )
        // Bots
        .route("/api/v1/strategies", get(strategies::list_strategies))
        .route("/api/v1/strategies", post(strategies::save_strategy))
        .route(
            "/api/v1/strategies/validate",
            post(strategies::validate_strategy),
        )
        .route(
            "/api/v1/strategies/evaluate",
            post(strategies::evaluate_draft),
        )
        .route("/api/v1/strategies/:id", get(strategies::get_strategy))
        .route(
            "/api/v1/strategies/:id",
            delete(strategies::delete_strategy),
        )
        .route(
            "/api/v1/strategies/:id/evaluate",
            get(strategies::evaluate_strategy),
        )
        .route(
            "/api/v1/strategies/:id/execute",
            post(strategies::execute_strategy),
        )
        // Plugins: shareable bundles of the bots above.
        .route("/api/v1/plugins", get(plugins::list_plugins))
        .route("/api/v1/plugins", post(plugins::install_plugin))
        .route("/api/v1/plugins/review", post(plugins::review_plugin))
        .route("/api/v1/plugins/export", post(plugins::export_plugin))
        .route("/api/v1/plugins/:id", delete(plugins::uninstall_plugin))
        // The demo run: the user's target, and whether a bot is trading it.
        .route("/api/v1/demo/session", get(demo::get_session))
        .route("/api/v1/demo/session", post(demo::start_session))
        .route("/api/v1/demo/session", delete(demo::end_session))
        .route("/api/v1/demo/mode", put(demo::set_mode))
        .route("/api/v1/sectors", get(search::list_sectors))
        .route("/api/v1/assistant/ask", post(assistant::ask))
        .route("/api/v1/screener", get(screener::run_screen))
        .route("/api/v1/scanner", get(screener::run_scan))
        // VaR, CVaR, drawdown and a simulation, reported side by side.
        .route("/api/v1/risk", get(risk::get_risk))
        // Portfolio optimisation and the correlation behind it.
        .route("/api/v1/portfolio/optimise", post(optimise::post_optimise))
        // Reading an article in place, as an attributed excerpt.
        .route("/api/v1/news/article", get(news::read_article))
        // How the models are actually doing, measured against what happened.
        .route("/api/v1/models/scorecard", get(scorecard::get_scorecard))
        // The real book: holdings and dividends the user records themselves.
        .route("/api/v1/holdings", get(holdings::list_holdings))
        .route("/api/v1/holdings", post(holdings::save_holding))
        .route("/api/v1/holdings/:id", delete(holdings::delete_holding))
        .route(
            "/api/v1/holdings/portfolio",
            get(holdings::get_real_portfolio),
        )
        .route("/api/v1/dividends", get(holdings::list_dividends))
        .route("/api/v1/dividends", post(holdings::save_dividend))
        .route("/api/v1/dividends/:id", delete(holdings::delete_dividend))
        // Exchange connections: read-only API keys, and syncing from them.
        .route("/api/v1/exchanges", get(exchanges::list_venues))
        .route(
            "/api/v1/exchanges/connections",
            get(exchanges::list_connections),
        )
        .route("/api/v1/exchanges/connections", post(exchanges::connect))
        .route(
            "/api/v1/exchanges/connections/:exchange/:label",
            delete(exchanges::disconnect),
        )
        .route(
            "/api/v1/exchanges/connections/:exchange/:label/sync",
            post(exchanges::sync),
        )
        // Crypto tax: history, cost basis, portfolio, filing figures.
        .route("/api/v1/crypto/transactions", get(tax::list_transactions))
        .route("/api/v1/crypto/transactions", post(tax::save_transaction))
        .route(
            "/api/v1/crypto/transactions/:id",
            delete(tax::delete_transaction),
        )
        .route("/api/v1/crypto/venues/:venue", delete(tax::delete_venue))
        .route("/api/v1/crypto/import", post(tax::import_csv))
        .route("/api/v1/crypto/formats", get(tax::list_formats))
        .route("/api/v1/crypto/ledger", get(tax::get_ledger))
        .route("/api/v1/crypto/report/:year", get(tax::get_report))
        .route("/api/v1/crypto/report/:year/export", get(tax::export_year))
        .route("/api/v1/crypto/portfolio", get(tax::get_portfolio))
        .route("/api/v1/crypto/simulate", post(tax::simulate_trade))
        .route("/api/v1/crypto/gain-cap", post(tax::gain_cap))
        .route("/api/v1/crypto/settings", get(tax::get_settings))
        .route("/api/v1/crypto/settings", put(tax::update_settings))
        .route("/api/v1/crypto/prices", get(tax::list_manual_prices))
        .route("/api/v1/crypto/prices", post(tax::set_manual_price))
        .route(
            "/api/v1/crypto/prices/:asset/:quote",
            delete(tax::delete_manual_price),
        )
        .route("/api/v1/crypto/wallets", get(tax::list_wallets))
        .route("/api/v1/crypto/wallets", post(tax::add_wallet))
        .route(
            "/api/v1/crypto/wallets/:chain/:address",
            delete(tax::remove_wallet),
        )
        .route(
            "/api/v1/crypto/wallets/:chain/:address/scan",
            post(tax::scan_wallet),
        )
        // Goals and projection
        .route(
            "/api/v1/portfolio/projection",
            get(goals::project_portfolio),
        )
        .route("/api/v1/goals", get(goals::list_goals))
        .route("/api/v1/goals", post(goals::save_goal))
        .route("/api/v1/goals/assess", post(goals::assess_goal))
        // Trading desk
        .route("/api/v1/trading/mode", get(trading::get_trading_mode))
        .route("/api/v1/trading/account", get(trading::get_account))
        .route("/api/v1/trading/orders", post(trading::place_order))
        .route(
            "/api/v1/trading/positions/close",
            post(trading::close_position),
        )
        // Legacy paper-trading surface, kept for existing clients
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
        // Realtime
        .route("/ws/market", get(stream::quotes_ws))
        .with_state(state)
}
