//! Trade execution and reporting

use crate::order::OrderStatus;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Execution report after order placement
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionReport {
    pub order_id: String,
    pub status: OrderStatus,
    pub filled_quantity: f64,
    pub filled_price: f64,
    pub commission: f64,
    pub executed_at: DateTime<Utc>,
}

impl ExecutionReport {
    /// Calculate net proceeds (filled quantity * filled price - commission)
    pub fn net_proceeds(&self) -> f64 {
        (self.filled_quantity * self.filled_price) - self.commission
    }

    /// Calculate execution cost per unit
    pub fn cost_per_unit(&self) -> f64 {
        if self.filled_quantity > 0.0 {
            (self.filled_price * self.filled_quantity + self.commission) / self.filled_quantity
        } else {
            0.0
        }
    }
}

/// Execution engine for managing order lifecycle
pub struct ExecutionEngine {
    name: String,
}

impl ExecutionEngine {
    pub fn new(name: String) -> Self {
        Self { name }
    }

    /// Validate order before submission
    pub fn validate_order(&self, quantity: f64, price: Option<f64>) -> Result<(), String> {
        if quantity <= 0.0 {
            return Err("Order quantity must be positive".to_string());
        }

        if let Some(p) = price {
            if p <= 0.0 {
                return Err("Order price must be positive".to_string());
            }
        }

        Ok(())
    }

    /// Calculate commission for an order
    pub fn calculate_commission(&self, notional_value: f64) -> f64 {
        // Example: $0.01 per share or 0.1% minimum
        (notional_value * 0.001).max(1.0)
    }

    /// Estimate slippage
    pub fn estimate_slippage(&self, symbol: &str, quantity: f64, _side: &str) -> f64 {
        // Base slippage: 0.05%
        let base_slippage = 0.0005;
        // Increase for large orders
        let size_multiplier = (quantity / 10000.0).min(2.0);
        base_slippage * (1.0 + size_multiplier)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_order_quantity() {
        let engine = ExecutionEngine::new("test".to_string());
        assert!(engine.validate_order(100.0, Some(150.0)).is_ok());
        assert!(engine.validate_order(-100.0, Some(150.0)).is_err());
        assert!(engine.validate_order(0.0, Some(150.0)).is_err());
    }

    #[test]
    fn calculates_commission() {
        let engine = ExecutionEngine::new("test".to_string());
        let commission = engine.calculate_commission(10000.0);
        assert!(commission >= 1.0); // Minimum $1
        assert!(commission <= 20.0); // 0.1% max
    }

    #[test]
    fn estimates_slippage() {
        let engine = ExecutionEngine::new("test".to_string());
        let small_slippage = engine.estimate_slippage("AAPL", 100.0, "buy");
        let large_slippage = engine.estimate_slippage("AAPL", 100000.0, "buy");
        assert!(large_slippage > small_slippage);
    }

    #[test]
    fn execution_report_net_proceeds() {
        let report = ExecutionReport {
            order_id: "test-1".to_string(),
            status: OrderStatus::Filled,
            filled_quantity: 100.0,
            filled_price: 150.0,
            commission: 10.0,
            executed_at: Utc::now(),
        };

        assert_eq!(report.net_proceeds(), 14990.0);
    }
}
