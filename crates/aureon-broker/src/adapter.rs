//! Broker adapter implementations for different brokers

use crate::{AccountInfo, Broker, ConnectionStatus, Order, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrokerConfig {
    pub broker_type: String, // "alpaca", "interactive", "mock", etc.
    pub api_key: String,
    pub api_secret: String,
    pub sandbox: bool,
    pub base_url: Option<String>,
}

/// Factory for creating broker adapters
pub struct BrokerAdapter;

impl BrokerAdapter {
    /// Create a broker connection based on config
    pub async fn create(
        config: BrokerConfig,
    ) -> Result<Box<dyn Broker>> {
        match config.broker_type.as_str() {
            "mock" => {
                let broker = crate::MockBroker::new();
                Ok(Box::new(broker))
            }
            "alpaca" => {
                // Placeholder for Alpaca broker integration
                Err(crate::error::BrokerError::UnsupportedBroker(
                    "alpaca".to_string(),
                ))
            }
            "interactive" => {
                // Placeholder for Interactive Brokers integration
                Err(crate::error::BrokerError::UnsupportedBroker(
                    "interactive".to_string(),
                ))
            }
            _ => Err(crate::error::BrokerError::UnsupportedBroker(
                config.broker_type.clone(),
            )),
        }
    }
}

/// Mock adapter for testing
pub struct MockBrokerAdapter {
    config: BrokerConfig,
    inner: crate::MockBroker,
}

impl MockBrokerAdapter {
    pub fn new(config: BrokerConfig) -> Self {
        Self {
            config,
            inner: crate::MockBroker::new(),
        }
    }
}

#[async_trait]
impl Broker for MockBrokerAdapter {
    async fn connect(&self) -> Result<()> {
        self.inner.connect().await
    }

    async fn disconnect(&self) -> Result<()> {
        self.inner.disconnect().await
    }

    fn status(&self) -> ConnectionStatus {
        self.inner.status()
    }

    async fn get_account_info(&self) -> Result<AccountInfo> {
        self.inner.get_account_info().await
    }

    async fn place_order(
        &self,
        order: Order,
    ) -> Result<crate::ExecutionReport> {
        self.inner.place_order(order).await
    }

    async fn cancel_order(&self, order_id: &str) -> Result<()> {
        self.inner.cancel_order(order_id).await
    }

    async fn get_order_status(
        &self,
        order_id: &str,
    ) -> Result<crate::OrderStatus> {
        self.inner.get_order_status(order_id).await
    }

    async fn get_open_orders(&self) -> Result<Vec<Order>> {
        self.inner.get_open_orders().await
    }

    async fn get_order_history(&self, limit: usize) -> Result<Vec<Order>> {
        self.inner.get_order_history(limit).await
    }

    fn broker_name(&self) -> &'static str {
        "mock_adapter"
    }
}
