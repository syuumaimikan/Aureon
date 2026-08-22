//! Broker connectivity abstractions and execution adapters.

pub mod order;
pub mod execution;
pub mod adapter;
pub mod error;

pub use order::{Order, OrderType, OrderStatus, OrderSide};
pub use execution::{ExecutionReport, ExecutionEngine};
pub use adapter::{BrokerAdapter, BrokerConfig};
pub use error::{BrokerError, Result};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

/// Broker connection status
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionStatus {
    Connected,
    Connecting,
    Disconnected,
    Error,
}

/// Live broker account information
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountInfo {
    pub account_id: String,
    pub balance: f64,
    pub available_cash: f64,
    pub equity: f64,
    pub buying_power: f64,
    pub last_updated: DateTime<Utc>,
}

/// Trait for broker implementations
#[async_trait]
pub trait Broker: Send + Sync {
    /// Connect to broker
    async fn connect(&self) -> Result<()>;

    /// Disconnect from broker
    async fn disconnect(&self) -> Result<()>;

    /// Get connection status
    fn status(&self) -> ConnectionStatus;

    /// Get account information
    async fn get_account_info(&self) -> Result<AccountInfo>;

    /// Place an order
    async fn place_order(&self, order: Order) -> Result<ExecutionReport>;

    /// Cancel an order
    async fn cancel_order(&self, order_id: &str) -> Result<()>;

    /// Get order status
    async fn get_order_status(&self, order_id: &str) -> Result<OrderStatus>;

    /// Get all open orders
    async fn get_open_orders(&self) -> Result<Vec<Order>>;

    /// Get order history
    async fn get_order_history(&self, limit: usize) -> Result<Vec<Order>>;

    /// Get broker name
    fn broker_name(&self) -> &'static str;
}

/// Mock broker for paper trading
pub struct MockBroker {
    status: std::sync::Mutex<ConnectionStatus>,
    account: std::sync::Mutex<AccountInfo>,
    orders: std::sync::Mutex<Vec<Order>>,
}

impl MockBroker {
    pub fn new() -> Self {
        Self {
            status: std::sync::Mutex::new(ConnectionStatus::Disconnected),
            account: std::sync::Mutex::new(AccountInfo {
                account_id: "mock-account-001".to_string(),
                balance: 100_000.0,
                available_cash: 100_000.0,
                equity: 100_000.0,
                buying_power: 400_000.0,
                last_updated: Utc::now(),
            }),
            orders: std::sync::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl Broker for MockBroker {
    async fn connect(&self) -> Result<()> {
        *self.status.lock().unwrap() = ConnectionStatus::Connected;
        Ok(())
    }

    async fn disconnect(&self) -> Result<()> {
        *self.status.lock().unwrap() = ConnectionStatus::Disconnected;
        Ok(())
    }

    fn status(&self) -> ConnectionStatus {
        *self.status.lock().unwrap()
    }

    async fn get_account_info(&self) -> Result<AccountInfo> {
        Ok(self.account.lock().unwrap().clone())
    }

    async fn place_order(&self, mut order: Order) -> Result<ExecutionReport> {
        order.status = OrderStatus::Filled;
        order.filled_quantity = order.quantity;
        order.filled_price = Some(order.price.unwrap_or(100.0));
        order.filled_at = Some(Utc::now());

        let report = ExecutionReport {
            order_id: order.id.clone(),
            status: OrderStatus::Filled,
            filled_quantity: order.quantity,
            filled_price: order.price.unwrap_or(100.0),
            commission: 0.0,
            executed_at: Utc::now(),
        };

        self.orders.lock().unwrap().push(order);
        Ok(report)
    }

    async fn cancel_order(&self, order_id: &str) -> Result<()> {
        let mut orders = self.orders.lock().unwrap();
        if let Some(order) = orders.iter_mut().find(|o| o.id == order_id) {
            order.status = OrderStatus::Cancelled;
            Ok(())
        } else {
            Err(BrokerError::OrderNotFound(order_id.to_string()))
        }
    }

    async fn get_order_status(&self, order_id: &str) -> Result<OrderStatus> {
        self.orders
            .lock()
            .unwrap()
            .iter()
            .find(|o| o.id == order_id)
            .map(|o| o.status.clone())
            .ok_or_else(|| BrokerError::OrderNotFound(order_id.to_string()))
    }

    async fn get_open_orders(&self) -> Result<Vec<Order>> {
        Ok(self
            .orders
            .lock()
            .unwrap()
            .iter()
            .filter(|o| o.status == OrderStatus::Pending || o.status == OrderStatus::PartiallyFilled)
            .cloned()
            .collect())
    }

    async fn get_order_history(&self, limit: usize) -> Result<Vec<Order>> {
        let orders = self.orders.lock().unwrap();
        Ok(orders.iter().take(limit).cloned().collect())
    }

    fn broker_name(&self) -> &'static str {
        "mock"
    }
}

pub fn broker_subsystem_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_broker_workflow() {
        let broker = MockBroker::new();

        assert_eq!(broker.status(), ConnectionStatus::Disconnected);

        broker.connect().await.unwrap();
        assert_eq!(broker.status(), ConnectionStatus::Connected);

        let account = broker.get_account_info().await.unwrap();
        assert_eq!(account.balance, 100_000.0);

        let order = Order {
            id: Uuid::new_v4().to_string(),
            symbol: "AAPL".to_string(),
            order_type: OrderType::Market,
            side: OrderSide::Buy,
            quantity: 100.0,
            price: Some(150.0),
            status: OrderStatus::Pending,
            filled_quantity: 0.0,
            filled_price: None,
            created_at: Utc::now(),
            filled_at: None,
        };

        let report = broker.place_order(order).await.unwrap();
        assert_eq!(report.status, OrderStatus::Filled);
        assert_eq!(report.filled_quantity, 100.0);

        broker.disconnect().await.unwrap();
        assert_eq!(broker.status(), ConnectionStatus::Disconnected);
    }
}
