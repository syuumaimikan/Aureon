//! Simulated trading against real market prices.
//!
//! This crate backs Aureon's demo mode: the user trades a real live tape with
//! fake money, so an AI prediction can be tested end to end before any real
//! order is ever considered. Live routing deliberately lives elsewhere — see
//! `aureon-broker` — and [`engine::PaperTradingEngine`] refuses
//! [`aureon_core::TradingMode::Live`] outright rather than silently simulating
//! a fill the user believes is real.

pub mod account;
pub mod engine;

pub use account::{
    OrderSource, PaperAccount, PaperEquityPoint, PaperOrder, PaperPosition, DEFAULT_BASE_CURRENCY,
    DEFAULT_INITIAL_CASH, EQUITY_HISTORY_LIMIT,
};
pub use engine::{OrderReceipt, OrderRequest, PaperTradingEngine, TradingError};

pub fn paper_trading_subsystem_ready() -> bool {
    true
}
