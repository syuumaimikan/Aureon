//! Execution adapters. Live venue adapters stay out of this crate until
//! credentials, kill-switches, and compliance controls are in place.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderSide {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrokerOrder {
    pub symbol: String,
    pub side: OrderSide,
    pub quantity: f64,
    pub mark_price: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrokerFill {
    pub symbol: String,
    pub side: OrderSide,
    pub quantity: f64,
    pub fill_price: f64,
    pub fee: f64,
    pub slippage: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ExecutionAssumptions {
    pub fee_bps: f64,
    pub slippage_bps: f64,
}

impl Default for ExecutionAssumptions {
    fn default() -> Self {
        Self {
            fee_bps: 5.0,
            slippage_bps: 3.0,
        }
    }
}

#[derive(Debug, Error)]
pub enum BrokerError {
    #[error("quantity must be positive")]
    InvalidQuantity,
    #[error("mark price must be positive")]
    InvalidPrice,
}

pub trait ExecutionVenue {
    fn execute(&self, order: BrokerOrder) -> Result<BrokerFill, BrokerError>;
}

pub struct SimulatedBroker {
    pub assumptions: ExecutionAssumptions,
}

impl SimulatedBroker {
    pub fn new(assumptions: ExecutionAssumptions) -> Self {
        Self { assumptions }
    }

    pub fn paper_default() -> Self {
        Self::new(ExecutionAssumptions::default())
    }
}

impl ExecutionVenue for SimulatedBroker {
    fn execute(&self, order: BrokerOrder) -> Result<BrokerFill, BrokerError> {
        if order.quantity <= 0.0 {
            return Err(BrokerError::InvalidQuantity);
        }
        if order.mark_price <= 0.0 {
            return Err(BrokerError::InvalidPrice);
        }

        let slippage = order.mark_price * self.assumptions.slippage_bps / 10_000.0;
        let fill_price = match order.side {
            OrderSide::Buy => order.mark_price + slippage,
            OrderSide::Sell => (order.mark_price - slippage).max(0.0001),
        };
        let fee = fill_price * order.quantity * self.assumptions.fee_bps / 10_000.0;

        Ok(BrokerFill {
            symbol: order.symbol,
            side: order.side,
            quantity: order.quantity,
            fill_price,
            fee,
            slippage,
        })
    }
}

pub fn round_trip_cost_fraction(assumptions: ExecutionAssumptions) -> f64 {
    (assumptions.fee_bps + assumptions.slippage_bps) / 10_000.0 * 2.0
}

pub fn broker_subsystem_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buy_fill_includes_fee_and_slippage() {
        let broker = SimulatedBroker::paper_default();
        let fill = broker
            .execute(BrokerOrder {
                symbol: "AAPL".to_string(),
                side: OrderSide::Buy,
                quantity: 10.0,
                mark_price: 100.0,
            })
            .expect("fill");
        assert!(fill.fill_price > 100.0);
        assert!(fill.fee > 0.0);
    }
}
