//! Account state for simulated trading.
//!
//! Quantities are **signed**: positive is long, negative is short. That keeps
//! one code path for both directions — a fill is always
//! `quantity += side.signum() * filled`, and a position closes when the
//! quantity crosses zero.

use aureon_core::{InstrumentId, OrderType, TradeSide, TradingMode};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What caused an order to be placed. Kept on the record so the trade log can
/// separate the user's own clicks from the AI's automated entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderSource {
    /// The user placed it from the order ticket.
    Manual,
    /// An AI signal triggered it.
    AiSignal,
    /// The risk engine forced an exit.
    RiskExit,
}

impl OrderSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AiSignal => "ai_signal",
            Self::RiskExit => "risk_exit",
        }
    }
}

/// An open position in one instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperPosition {
    pub instrument: InstrumentId,
    /// Signed: positive long, negative short.
    pub quantity: f64,
    pub average_price: f64,
    /// Last price this position was marked at.
    pub mark_price: f64,
    pub unrealized_pnl: f64,
    /// Unrealized P&L as a fraction of the position's cost basis.
    pub unrealized_pnl_pct: f64,
    pub market_value: f64,
    pub opened_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl PaperPosition {
    pub fn is_long(&self) -> bool {
        self.quantity > 0.0
    }

    pub fn is_short(&self) -> bool {
        self.quantity < 0.0
    }

    /// Re-price against `mark_price` and refresh the derived P&L fields.
    pub fn mark(&mut self, mark_price: f64) {
        if mark_price <= 0.0 {
            return;
        }
        self.mark_price = mark_price;
        self.market_value = self.quantity * mark_price;
        self.unrealized_pnl = (mark_price - self.average_price) * self.quantity;
        let cost_basis = (self.average_price * self.quantity).abs();
        self.unrealized_pnl_pct = if cost_basis > f64::EPSILON {
            self.unrealized_pnl / cost_basis
        } else {
            0.0
        };
        self.updated_at = Utc::now();
    }
}

/// A filled order. Aureon records fills, not intents: an order only lands in
/// the ledger once it has a price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperOrder {
    pub id: Uuid,
    pub instrument: InstrumentId,
    pub side: TradeSide,
    pub order_type: OrderType,
    pub quantity: f64,
    /// Quote price before fees and slippage.
    pub mark_price: f64,
    /// Price actually paid or received.
    pub price: f64,
    pub fee: f64,
    pub slippage: f64,
    /// Realized P&L booked by this fill (non-zero only when it closed size).
    pub realized_pnl: f64,
    pub source: OrderSource,
    pub mode: TradingMode,
    pub created_at: DateTime<Utc>,
}

impl PaperOrder {
    /// Signed cash impact of the fill, fees included.
    pub fn cash_delta(&self) -> f64 {
        -self.side.signum() * self.price * self.quantity - self.fee
    }
}

/// One sample of the equity curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperEquityPoint {
    pub timestamp: DateTime<Utc>,
    pub equity: f64,
    pub cash: f64,
    pub invested_value: f64,
}

/// How many equity samples are retained. Enough for an intraday curve without
/// growing without bound in a long-lived process.
pub const EQUITY_HISTORY_LIMIT: usize = 500;

/// Default starting balance for a fresh demo account: one million yen.
///
/// A round, recognisable figure to a Japanese user, and large enough that a
/// single lot of a ¥3,000 share is a sensible fraction of the book rather
/// than the whole of it.
pub const DEFAULT_INITIAL_CASH: f64 = 1_000_000.0;

/// What a demo account is denominated in.
///
/// Every figure inside an account is in this currency, including the marks on
/// positions listed abroad -- conversion happens before anything reaches the
/// engine. See `aureon_core::currency` for why that boundary exists.
pub const DEFAULT_BASE_CURRENCY: &str = "JPY";

/// A simulated brokerage account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperAccount {
    pub mode: TradingMode,
    pub base_currency: String,
    pub initial_cash: f64,
    pub cash: f64,
    pub realized_pnl: f64,
    pub unrealized_pnl: f64,
    pub total_equity: f64,
    /// Total return against the starting balance.
    pub total_return: f64,
    pub positions: Vec<PaperPosition>,
    pub orders: Vec<PaperOrder>,
    pub equity_history: Vec<PaperEquityPoint>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for PaperAccount {
    fn default() -> Self {
        Self::new(DEFAULT_INITIAL_CASH)
    }
}

impl PaperAccount {
    pub fn new(initial_cash: f64) -> Self {
        let initial_cash = initial_cash.max(0.0);
        let now = Utc::now();
        Self {
            mode: TradingMode::Demo,
            base_currency: DEFAULT_BASE_CURRENCY.to_string(),
            initial_cash,
            cash: initial_cash,
            realized_pnl: 0.0,
            unrealized_pnl: 0.0,
            total_equity: initial_cash,
            total_return: 0.0,
            positions: Vec::new(),
            orders: Vec::new(),
            equity_history: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }

    /// Find an open position by symbol, ignoring case.
    pub fn position(&self, symbol: &str) -> Option<&PaperPosition> {
        self.positions
            .iter()
            .find(|position| position.instrument.symbol.eq_ignore_ascii_case(symbol))
    }

    pub fn position_mut(&mut self, symbol: &str) -> Option<&mut PaperPosition> {
        self.positions
            .iter_mut()
            .find(|position| position.instrument.symbol.eq_ignore_ascii_case(symbol))
    }

    /// Sum of position market values. Short positions contribute negatively.
    pub fn invested_value(&self) -> f64 {
        self.positions
            .iter()
            .map(|position| position.market_value)
            .sum()
    }

    /// Cash that is not already committed to open positions.
    pub fn buying_power(&self) -> f64 {
        self.cash.max(0.0)
    }

    /// Recompute equity, P&L, and the return figure, then append a curve point.
    pub fn recalculate(&mut self) {
        let invested_value = self.invested_value();
        self.unrealized_pnl = self
            .positions
            .iter()
            .map(|position| position.unrealized_pnl)
            .sum();
        self.total_equity = self.cash + invested_value;
        self.total_return = if self.initial_cash > f64::EPSILON {
            (self.total_equity - self.initial_cash) / self.initial_cash
        } else {
            0.0
        };
        self.updated_at = Utc::now();

        self.equity_history.push(PaperEquityPoint {
            timestamp: self.updated_at,
            equity: self.total_equity,
            cash: self.cash,
            invested_value,
        });

        if self.equity_history.len() > EQUITY_HISTORY_LIMIT {
            let overflow = self.equity_history.len() - EQUITY_HISTORY_LIMIT;
            self.equity_history.drain(0..overflow);
        }
    }

    /// Wipe positions and orders, restoring the starting balance.
    pub fn reset(&mut self, initial_cash: Option<f64>) {
        let cash = initial_cash.unwrap_or(self.initial_cash).max(0.0);
        *self = Self::new(cash);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aureon_core::AssetClass;

    fn position(quantity: f64, average_price: f64) -> PaperPosition {
        let now = Utc::now();
        PaperPosition {
            instrument: InstrumentId::new("AAPL", AssetClass::Stock),
            quantity,
            average_price,
            mark_price: average_price,
            unrealized_pnl: 0.0,
            unrealized_pnl_pct: 0.0,
            market_value: quantity * average_price,
            opened_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn long_position_gains_when_price_rises() {
        let mut position = position(10.0, 100.0);
        position.mark(110.0);
        assert!((position.unrealized_pnl - 100.0).abs() < 1e-9);
        assert!((position.unrealized_pnl_pct - 0.1).abs() < 1e-9);
    }

    #[test]
    fn short_position_gains_when_price_falls() {
        let mut position = position(-10.0, 100.0);
        position.mark(90.0);
        assert!((position.unrealized_pnl - 100.0).abs() < 1e-9);
        assert!(position.is_short());
    }

    #[test]
    fn equity_history_is_capped() {
        let mut account = PaperAccount::new(1_000.0);
        for _ in 0..(EQUITY_HISTORY_LIMIT + 25) {
            account.recalculate();
        }
        assert_eq!(account.equity_history.len(), EQUITY_HISTORY_LIMIT);
    }

    #[test]
    fn reset_restores_starting_balance() {
        let mut account = PaperAccount::new(5_000.0);
        account.cash = 12.0;
        account.positions.push(position(1.0, 50.0));
        account.reset(None);

        assert_eq!(account.cash, 5_000.0);
        assert!(account.positions.is_empty());
    }
}
