//! Order execution against real market prices.
//!
//! Demo mode is not a toy: every fill goes through the same simulated broker
//! that applies fees and slippage, positions net correctly on reversal, and
//! shorts require full cash coverage. The only thing that differs from live is
//! that no order leaves the process.

use std::collections::HashMap;

use aureon_broker::{
    BrokerOrder, ExecutionAssumptions, ExecutionVenue, OrderSide as BrokerSide, SimulatedBroker,
};
use aureon_core::{decimal_to_f64, Candle, InstrumentId, OrderType, TradeSide, TradingMode};
use aureon_portfolio::{PortfolioEngine, SignalDecision, SuggestedAction};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::account::{OrderSource, PaperAccount, PaperOrder, PaperPosition};

/// Positions smaller than this are treated as closed. Floating point residue
/// from a full close would otherwise leave a dust position on the books.
const DUST_QUANTITY: f64 = 1e-9;

#[derive(Debug, Error, PartialEq)]
pub enum TradingError {
    #[error("quantity must be greater than zero")]
    InvalidQuantity,

    #[error("price must be greater than zero")]
    InvalidPrice,

    #[error("insufficient buying power: need {required:.2}, have {available:.2}")]
    InsufficientFunds { required: f64, available: f64 },

    #[error("no open position in {0}")]
    NoPosition(String),

    #[error("live trading is not enabled on this deployment")]
    LiveTradingDisabled,

    #[error("broker rejected the order: {0}")]
    Rejected(String),
}

/// An order the caller wants filled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderRequest {
    pub instrument: InstrumentId,
    pub side: TradeSide,
    #[serde(default = "default_order_type")]
    pub order_type: OrderType,
    /// Units to trade. Ignored when `notional` is set.
    pub quantity: Option<f64>,
    /// Cash value to trade; converted to quantity at the mark price.
    pub notional: Option<f64>,
    /// Live quote the fill is priced from.
    pub mark_price: f64,
    #[serde(default = "default_source")]
    pub source: OrderSource,
}

fn default_order_type() -> OrderType {
    OrderType::Market
}

fn default_source() -> OrderSource {
    OrderSource::Manual
}

impl OrderRequest {
    /// Market buy for a cash amount — the shape the order ticket uses most.
    pub fn market_notional(
        instrument: InstrumentId,
        side: TradeSide,
        notional: f64,
        mark_price: f64,
    ) -> Self {
        Self {
            instrument,
            side,
            order_type: OrderType::Market,
            quantity: None,
            notional: Some(notional),
            mark_price,
            source: OrderSource::Manual,
        }
    }

    /// Resolve the request into a unit quantity.
    fn resolved_quantity(&self) -> Result<f64, TradingError> {
        if self.mark_price <= 0.0 {
            return Err(TradingError::InvalidPrice);
        }

        let quantity = match (self.quantity, self.notional) {
            (Some(quantity), _) if quantity > 0.0 => quantity,
            (_, Some(notional)) if notional > 0.0 => notional / self.mark_price,
            _ => return Err(TradingError::InvalidQuantity),
        };

        if !quantity.is_finite() || quantity <= 0.0 {
            return Err(TradingError::InvalidQuantity);
        }

        Ok(quantity)
    }
}

/// The result of a successful fill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderReceipt {
    pub order: PaperOrder,
    /// Position after the fill, or `None` when the fill closed it out.
    pub position: Option<PaperPosition>,
    pub cash_after: f64,
    pub equity_after: f64,
}

pub struct PaperTradingEngine;

impl PaperTradingEngine {
    /// Fill `request` against `account`.
    ///
    /// `mode` is checked here rather than at the route so no caller can reach
    /// a live fill by accident; live routing is not implemented, so
    /// [`TradingMode::Live`] is refused outright.
    pub fn place_order(
        account: &mut PaperAccount,
        request: OrderRequest,
        mode: TradingMode,
    ) -> Result<OrderReceipt, TradingError> {
        if mode.is_real_money() {
            return Err(TradingError::LiveTradingDisabled);
        }

        let quantity = request.resolved_quantity()?;
        let broker = SimulatedBroker::new(ExecutionAssumptions::default());
        let fill = broker
            .execute(BrokerOrder {
                symbol: request.instrument.symbol.clone(),
                side: match request.side {
                    TradeSide::Buy => BrokerSide::Buy,
                    TradeSide::Sell => BrokerSide::Sell,
                },
                quantity,
                mark_price: request.mark_price,
            })
            .map_err(|error| TradingError::Rejected(error.to_string()))?;

        let cash_delta = -request.side.signum() * fill.fill_price * fill.quantity - fill.fee;
        let existing_quantity = account
            .position(&request.instrument.symbol)
            .map(|position| position.quantity)
            .unwrap_or(0.0);
        let signed_fill = request.side.signum() * fill.quantity;
        let opens_exposure = existing_quantity == 0.0
            || existing_quantity.signum() == signed_fill.signum()
            || (existing_quantity + signed_fill).abs() > existing_quantity.abs();

        // Only exposure-increasing fills consume buying power. Closing a
        // position releases cash and must never be blocked for lack of it.
        if opens_exposure {
            let required = (fill.fill_price * fill.quantity + fill.fee).abs();
            if required > account.buying_power() {
                return Err(TradingError::InsufficientFunds {
                    required,
                    available: account.buying_power(),
                });
            }
        }

        let realized_pnl = apply_fill_to_position(
            account,
            &request.instrument,
            signed_fill,
            fill.fill_price,
        );

        account.cash += cash_delta;
        account.realized_pnl += realized_pnl;

        let order = PaperOrder {
            id: Uuid::new_v4(),
            instrument: request.instrument.clone(),
            side: request.side,
            order_type: request.order_type,
            quantity: fill.quantity,
            mark_price: request.mark_price,
            price: fill.fill_price,
            fee: fill.fee,
            slippage: fill.slippage,
            realized_pnl,
            source: request.source,
            mode,
            created_at: Utc::now(),
        };
        account.orders.push(order.clone());

        // Re-mark the touched position so equity reflects the new fill price.
        if let Some(position) = account.position_mut(&request.instrument.symbol) {
            position.mark(request.mark_price);
        }
        account.recalculate();

        Ok(OrderReceipt {
            position: account.position(&request.instrument.symbol).cloned(),
            cash_after: account.cash,
            equity_after: account.total_equity,
            order,
        })
    }

    /// Flatten an open position at `mark_price`.
    pub fn close_position(
        account: &mut PaperAccount,
        instrument: &InstrumentId,
        mark_price: f64,
        source: OrderSource,
        mode: TradingMode,
    ) -> Result<OrderReceipt, TradingError> {
        let position = account
            .position(&instrument.symbol)
            .ok_or_else(|| TradingError::NoPosition(instrument.symbol.clone()))?;
        let quantity = position.quantity.abs();
        let side = if position.quantity > 0.0 {
            TradeSide::Sell
        } else {
            TradeSide::Buy
        };

        Self::place_order(
            account,
            OrderRequest {
                instrument: instrument.clone(),
                side,
                order_type: OrderType::Market,
                quantity: Some(quantity),
                notional: None,
                mark_price,
                source,
            },
            mode,
        )
    }

    /// Re-price every position from a symbol → price map and refresh equity.
    ///
    /// Symbols missing from the map keep their previous mark, so a partial
    /// quote refresh never zeroes out an untouched position.
    pub fn mark_to_market(account: &mut PaperAccount, prices: &HashMap<String, f64>) {
        for position in account.positions.iter_mut() {
            let symbol = position.instrument.symbol.to_ascii_uppercase();
            if let Some(price) = prices.get(&symbol).copied().filter(|price| *price > 0.0) {
                position.mark(price);
            }
        }
        account.recalculate();
    }

    /// Mark every position at a single price. Only correct for a
    /// single-instrument account; prefer [`Self::mark_to_market`].
    pub fn mark_all_at(account: &mut PaperAccount, mark_price: f64) {
        for position in account.positions.iter_mut() {
            position.mark(mark_price);
        }
        account.recalculate();
    }

    /// Run the AI pipeline over `candles` and act on its allocation plan.
    ///
    /// The decision is returned whether or not it produced a trade, because
    /// "the risk engine blocked this" is itself the answer the caller wants.
    pub fn evaluate_signal(
        account: &mut PaperAccount,
        instrument: InstrumentId,
        candles: Vec<Candle>,
        horizon_minutes: u32,
        mode: TradingMode,
    ) -> SignalDecision {
        let decision =
            PortfolioEngine::analyze(instrument.clone(), candles.clone(), horizon_minutes);
        let last_price = candles
            .last()
            .map(|candle| decimal_to_f64(&candle.close))
            .unwrap_or(0.0);

        if last_price <= 0.0 {
            return decision;
        }

        match decision.allocation.suggested_action {
            SuggestedAction::EnterLong => {
                let already_long = account
                    .position(&instrument.symbol)
                    .map(|position| position.is_long())
                    .unwrap_or(false);
                if !already_long {
                    let notional =
                        account.buying_power() * decision.allocation.target_position_fraction;
                    if notional > 0.0 {
                        let _ = Self::place_order(
                            account,
                            OrderRequest {
                                instrument: instrument.clone(),
                                side: TradeSide::Buy,
                                order_type: OrderType::Market,
                                quantity: None,
                                notional: Some(notional),
                                mark_price: last_price,
                                source: OrderSource::AiSignal,
                            },
                            mode,
                        );
                    }
                }
            }
            SuggestedAction::Exit => {
                if account.position(&instrument.symbol).is_some() {
                    let _ = Self::close_position(
                        account,
                        &instrument,
                        last_price,
                        OrderSource::RiskExit,
                        mode,
                    );
                }
            }
            SuggestedAction::Hold | SuggestedAction::NoTrade => {}
        }

        let mut prices = HashMap::new();
        prices.insert(instrument.symbol.to_ascii_uppercase(), last_price);
        Self::mark_to_market(account, &prices);

        decision
    }
}

/// Apply a signed fill to the position book and return the realized P&L.
///
/// Handles the four cases: open, add, reduce/close, and reverse. A reversal is
/// treated as a full close plus a new position at the fill price, which is
/// what makes the realized number correct when the fill crosses through zero.
fn apply_fill_to_position(
    account: &mut PaperAccount,
    instrument: &InstrumentId,
    signed_fill: f64,
    fill_price: f64,
) -> f64 {
    let now = Utc::now();

    let Some(index) = account
        .positions
        .iter()
        .position(|position| position.instrument.symbol.eq_ignore_ascii_case(&instrument.symbol))
    else {
        account.positions.push(PaperPosition {
            instrument: instrument.clone(),
            quantity: signed_fill,
            average_price: fill_price,
            mark_price: fill_price,
            unrealized_pnl: 0.0,
            unrealized_pnl_pct: 0.0,
            market_value: signed_fill * fill_price,
            opened_at: now,
            updated_at: now,
        });
        return 0.0;
    };

    let position = &mut account.positions[index];
    let previous_quantity = position.quantity;
    let new_quantity = previous_quantity + signed_fill;
    let mut realized = 0.0;

    if previous_quantity.signum() == signed_fill.signum() {
        // Adding to the position: blend the entry price.
        let total_cost = position.average_price * previous_quantity + fill_price * signed_fill;
        position.average_price = if new_quantity.abs() > DUST_QUANTITY {
            total_cost / new_quantity
        } else {
            fill_price
        };
    } else {
        // Reducing, closing, or reversing: book P&L on the closed portion.
        let closed_quantity = previous_quantity.abs().min(signed_fill.abs());
        realized = (fill_price - position.average_price) * closed_quantity * previous_quantity.signum();

        if new_quantity.abs() > DUST_QUANTITY && new_quantity.signum() != previous_quantity.signum()
        {
            // Reversal: the remainder is a brand new position at this price.
            position.average_price = fill_price;
            position.opened_at = now;
        }
    }

    position.quantity = new_quantity;
    position.updated_at = now;

    if position.quantity.abs() <= DUST_QUANTITY {
        account.positions.remove(index);
    } else {
        position.mark(fill_price);
    }

    realized
}

#[cfg(test)]
mod tests {
    use super::*;
    use aureon_core::AssetClass;
    use chrono::Duration;
    use rust_decimal::Decimal;

    fn instrument() -> InstrumentId {
        InstrumentId::new("AAPL", AssetClass::Stock)
    }

    fn buy(account: &mut PaperAccount, quantity: f64, price: f64) -> OrderReceipt {
        PaperTradingEngine::place_order(
            account,
            OrderRequest {
                instrument: instrument(),
                side: TradeSide::Buy,
                order_type: OrderType::Market,
                quantity: Some(quantity),
                notional: None,
                mark_price: price,
                source: OrderSource::Manual,
            },
            TradingMode::Demo,
        )
        .expect("buy should fill")
    }

    fn sell(account: &mut PaperAccount, quantity: f64, price: f64) -> OrderReceipt {
        PaperTradingEngine::place_order(
            account,
            OrderRequest {
                instrument: instrument(),
                side: TradeSide::Sell,
                order_type: OrderType::Market,
                quantity: Some(quantity),
                notional: None,
                mark_price: price,
                source: OrderSource::Manual,
            },
            TradingMode::Demo,
        )
        .expect("sell should fill")
    }

    #[test]
    fn buy_opens_a_long_position_and_debits_cash() {
        let mut account = PaperAccount::new(10_000.0);
        let receipt = buy(&mut account, 10.0, 100.0);

        assert!(account.cash < 10_000.0);
        let position = receipt.position.expect("position should exist");
        assert_eq!(position.quantity, 10.0);
        assert!(position.is_long());
    }

    #[test]
    fn round_trip_at_a_higher_price_books_a_profit() {
        let mut account = PaperAccount::new(10_000.0);
        buy(&mut account, 10.0, 100.0);
        let receipt = sell(&mut account, 10.0, 120.0);

        assert!(receipt.order.realized_pnl > 0.0);
        assert!(account.realized_pnl > 0.0);
        assert!(account.positions.is_empty(), "position should be flat");
    }

    #[test]
    fn round_trip_at_a_lower_price_books_a_loss() {
        let mut account = PaperAccount::new(10_000.0);
        buy(&mut account, 10.0, 100.0);
        let receipt = sell(&mut account, 10.0, 80.0);

        assert!(receipt.order.realized_pnl < 0.0);
        assert!(account.total_equity < 10_000.0);
    }

    #[test]
    fn adding_to_a_position_blends_the_entry_price() {
        let mut account = PaperAccount::new(100_000.0);
        buy(&mut account, 10.0, 100.0);
        let receipt = buy(&mut account, 10.0, 200.0);

        let position = receipt.position.expect("position should exist");
        assert_eq!(position.quantity, 20.0);
        // Both fills carry slippage, so compare against a tolerance.
        assert!(
            (position.average_price - 150.0).abs() < 1.0,
            "average price was {}",
            position.average_price
        );
    }

    #[test]
    fn selling_more_than_held_reverses_into_a_short() {
        let mut account = PaperAccount::new(100_000.0);
        buy(&mut account, 10.0, 100.0);
        let receipt = sell(&mut account, 25.0, 110.0);

        let position = receipt.position.expect("position should exist");
        assert_eq!(position.quantity, -15.0);
        assert!(position.is_short());
        // The 10 long units closed at a profit before the reversal.
        assert!(receipt.order.realized_pnl > 0.0);
    }

    #[test]
    fn short_position_profits_when_price_falls() {
        let mut account = PaperAccount::new(100_000.0);
        sell(&mut account, 10.0, 100.0);
        let receipt = buy(&mut account, 10.0, 80.0);

        assert!(receipt.order.realized_pnl > 0.0);
        assert!(account.positions.is_empty());
    }

    #[test]
    fn rejects_an_order_larger_than_buying_power() {
        let mut account = PaperAccount::new(1_000.0);
        let error = PaperTradingEngine::place_order(
            &mut account,
            OrderRequest {
                instrument: instrument(),
                side: TradeSide::Buy,
                order_type: OrderType::Market,
                quantity: Some(100.0),
                notional: None,
                mark_price: 100.0,
                source: OrderSource::Manual,
            },
            TradingMode::Demo,
        )
        .expect_err("order should be rejected");

        assert!(matches!(error, TradingError::InsufficientFunds { .. }));
        assert_eq!(account.cash, 1_000.0);
    }

    #[test]
    fn closing_is_allowed_even_with_no_spare_cash() {
        let mut account = PaperAccount::new(10_000.0);
        buy(&mut account, 99.0, 100.0);
        account.cash = 0.0;

        let receipt =
            PaperTradingEngine::close_position(
                &mut account,
                &instrument(),
                110.0,
                OrderSource::Manual,
                TradingMode::Demo,
            )
            .expect("closing should be allowed without buying power");

        assert!(receipt.position.is_none());
        assert!(account.cash > 0.0);
    }

    #[test]
    fn live_mode_is_refused() {
        let mut account = PaperAccount::new(10_000.0);
        let error = PaperTradingEngine::place_order(
            &mut account,
            OrderRequest::market_notional(instrument(), TradeSide::Buy, 500.0, 100.0),
            TradingMode::Live,
        )
        .expect_err("live orders must not fill");

        assert_eq!(error, TradingError::LiveTradingDisabled);
        assert!(account.orders.is_empty());
    }

    #[test]
    fn notional_orders_convert_to_quantity() {
        let mut account = PaperAccount::new(10_000.0);
        let receipt = PaperTradingEngine::place_order(
            &mut account,
            OrderRequest::market_notional(instrument(), TradeSide::Buy, 1_000.0, 100.0),
            TradingMode::Demo,
        )
        .expect("notional order should fill");

        assert!((receipt.order.quantity - 10.0).abs() < 1e-9);
    }

    #[test]
    fn mark_to_market_only_touches_quoted_symbols() {
        let mut account = PaperAccount::new(100_000.0);
        buy(&mut account, 10.0, 100.0);

        let mut prices = HashMap::new();
        prices.insert("MSFT".to_string(), 999.0);
        PaperTradingEngine::mark_to_market(&mut account, &prices);

        let position = account.position("AAPL").expect("position should exist");
        assert!(position.mark_price < 200.0, "unrelated quote moved the mark");
    }

    #[test]
    fn mark_to_market_updates_equity() {
        let mut account = PaperAccount::new(100_000.0);
        buy(&mut account, 10.0, 100.0);
        let equity_before = account.total_equity;

        let mut prices = HashMap::new();
        prices.insert("AAPL".to_string(), 150.0);
        PaperTradingEngine::mark_to_market(&mut account, &prices);

        assert!(account.total_equity > equity_before);
        assert!(account.unrealized_pnl > 0.0);
    }

    #[test]
    fn evaluate_signal_records_an_equity_point() {
        let now = Utc::now();
        let candles = (0..24)
            .map(|index| Candle {
                timestamp: now + Duration::minutes(index),
                open: Decimal::new(100 + index as i64, 0),
                high: Decimal::new(101 + index as i64, 0),
                low: Decimal::new(99 + index as i64, 0),
                close: Decimal::new(100 + index as i64 * 2, 0),
                volume: Decimal::new(1_000, 0),
            })
            .collect::<Vec<_>>();

        let mut account = PaperAccount::new(10_000.0);
        PaperTradingEngine::evaluate_signal(
            &mut account,
            instrument(),
            candles,
            60,
            TradingMode::Demo,
        );

        assert!(!account.equity_history.is_empty());
        assert!(account.total_equity > 0.0);
    }
}
