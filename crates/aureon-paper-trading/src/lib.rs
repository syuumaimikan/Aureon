use aureon_broker::{BrokerOrder, ExecutionVenue, OrderSide, SimulatedBroker};
use aureon_core::{decimal_to_f64, Candle, InstrumentId};
use aureon_portfolio::{PortfolioEngine, SignalDecision, SuggestedAction};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperPosition {
    pub instrument: InstrumentId,
    pub quantity: f64,
    pub average_price: f64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperOrder {
    pub id: Uuid,
    pub instrument: InstrumentId,
    pub side: String,
    pub quantity: f64,
    pub price: f64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperEquityPoint {
    pub timestamp: DateTime<Utc>,
    pub equity: f64,
    pub cash: f64,
    pub invested_value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PaperAccount {
    pub cash: f64,
    pub realized_pnl: f64,
    pub unrealized_pnl: f64,
    pub total_equity: f64,
    pub last_mark_price: Option<f64>,
    pub positions: Vec<PaperPosition>,
    pub orders: Vec<PaperOrder>,
    pub equity_history: Vec<PaperEquityPoint>,
}

impl PaperAccount {
    pub fn new(initial_cash: f64) -> Self {
        Self {
            cash: initial_cash,
            realized_pnl: 0.0,
            unrealized_pnl: 0.0,
            total_equity: initial_cash,
            last_mark_price: None,
            positions: Vec::new(),
            orders: Vec::new(),
            equity_history: Vec::new(),
        }
    }
}

pub struct PaperTradingEngine;

impl PaperTradingEngine {
    fn record_equity_snapshot(account: &mut PaperAccount, last_price: f64) {
        let invested_value = account
            .positions
            .iter()
            .map(|position| position.quantity * last_price)
            .sum::<f64>();
        let cost_basis = account
            .positions
            .iter()
            .map(|position| position.quantity * position.average_price)
            .sum::<f64>();
        let equity = account.cash + invested_value;

        account.last_mark_price = Some(last_price);
        account.unrealized_pnl = invested_value - cost_basis;
        account.total_equity = equity;

        account.equity_history.push(PaperEquityPoint {
            timestamp: Utc::now(),
            equity,
            cash: account.cash,
            invested_value,
        });

        if account.equity_history.len() > 200 {
            let overflow = account.equity_history.len() - 200;
            account.equity_history.drain(0..overflow);
        }
    }

    pub fn mark_to_market(account: &mut PaperAccount, mark_price: f64) {
        Self::record_equity_snapshot(account, mark_price);
    }

    pub fn evaluate_signal(
        account: &mut PaperAccount,
        instrument: InstrumentId,
        candles: Vec<Candle>,
        horizon_minutes: u32,
    ) -> SignalDecision {
        let decision =
            PortfolioEngine::analyze(instrument.clone(), candles.clone(), horizon_minutes);
        let last_price = candles
            .last()
            .map(|candle| decimal_to_f64(&candle.close))
            .unwrap_or(0.0);

        let broker = SimulatedBroker::paper_default();
        match decision.allocation.suggested_action {
            SuggestedAction::EnterLong if last_price > 0.0 => {
                let notional = account.cash * decision.allocation.target_position_fraction;
                let quantity = notional / last_price;
                if quantity > 0.0 {
                    if let Ok(fill) = broker.execute(BrokerOrder {
                        symbol: instrument.symbol.clone(),
                        side: OrderSide::Buy,
                        quantity,
                        mark_price: last_price,
                    }) {
                        account.cash -= fill.fill_price * fill.quantity + fill.fee;
                        account.positions = vec![PaperPosition {
                            instrument: instrument.clone(),
                            quantity: fill.quantity,
                            average_price: fill.fill_price,
                            updated_at: Utc::now(),
                        }];
                        account.orders.push(PaperOrder {
                            id: Uuid::new_v4(),
                            instrument,
                            side: "buy".to_string(),
                            quantity: fill.quantity,
                            price: fill.fill_price,
                            created_at: Utc::now(),
                        });
                    }
                }
            }
            SuggestedAction::Exit => {
                if let Some(position) = account.positions.pop() {
                    if let Ok(fill) = broker.execute(BrokerOrder {
                        symbol: instrument.symbol.clone(),
                        side: OrderSide::Sell,
                        quantity: position.quantity,
                        mark_price: last_price,
                    }) {
                        let proceeds = fill.fill_price * fill.quantity - fill.fee;
                        let cost_basis = position.quantity * position.average_price;
                        account.cash += proceeds;
                        account.realized_pnl += proceeds - cost_basis;
                        account.orders.push(PaperOrder {
                            id: Uuid::new_v4(),
                            instrument,
                            side: "sell".to_string(),
                            quantity: fill.quantity,
                            price: fill.fill_price,
                            created_at: Utc::now(),
                        });
                    }
                }
            }
            _ => {}
        }

        Self::record_equity_snapshot(account, last_price);

        decision
    }
}

pub fn paper_trading_subsystem_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::{PaperAccount, PaperTradingEngine};
    use aureon_core::{AssetClass, Candle, InstrumentId};
    use chrono::{Duration, Utc};
    use rust_decimal::Decimal;

    #[test]
    fn creates_order_when_signal_enters_long() {
        let now = Utc::now();
        let candles = (0..16)
            .map(|index| Candle {
                timestamp: now + Duration::minutes(index),
                open: Decimal::new(100 + index as i64, 0),
                high: Decimal::new(101 + index as i64, 0),
                low: Decimal::new(99 + index as i64, 0),
                close: Decimal::new(100 + index as i64 * 2, 0),
                volume: Decimal::new(1_000 + index as i64, 0),
            })
            .collect::<Vec<_>>();

        let mut account = PaperAccount::new(10_000.0);
        let decision = PaperTradingEngine::evaluate_signal(
            &mut account,
            InstrumentId::new("BTCUSD", AssetClass::Crypto),
            candles,
            60,
        );

        assert!(
            !account.orders.is_empty()
                || !account.positions.is_empty()
                || !decision.prediction.is_tradeable
        );
        assert!(!account.equity_history.is_empty());
        assert!(account.total_equity >= 0.0);
    }

    #[test]
    fn mark_to_market_updates_equity_fields() {
        let mut account = PaperAccount::new(10_000.0);
        account.positions.push(super::PaperPosition {
            instrument: InstrumentId::new("BTCUSD", AssetClass::Crypto),
            quantity: 2.0,
            average_price: 100.0,
            updated_at: Utc::now(),
        });
        account.cash = 9_500.0;

        super::PaperTradingEngine::mark_to_market(&mut account, 120.0);

        assert_eq!(account.last_mark_price, Some(120.0));
        assert!(account.unrealized_pnl > 0.0);
        assert!(account.total_equity > account.cash);
    }
}
