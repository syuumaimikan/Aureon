//! Order types and structures

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderSide {
    Buy,
    Sell,
}

impl OrderSide {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderType {
    Market,
    Limit,
    Stop,
    StopLimit,
}

impl OrderType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Market => "market",
            Self::Limit => "limit",
            Self::Stop => "stop",
            Self::StopLimit => "stop_limit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderStatus {
    Pending,
    PartiallyFilled,
    Filled,
    Cancelled,
    Rejected,
    Expired,
}

impl OrderStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Filled | Self::Cancelled | Self::Rejected | Self::Expired
        )
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::PartiallyFilled => "partially_filled",
            Self::Filled => "filled",
            Self::Cancelled => "cancelled",
            Self::Rejected => "rejected",
            Self::Expired => "expired",
        }
    }
}

/// Represents a trading order
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub id: String,
    pub symbol: String,
    pub order_type: OrderType,
    pub side: OrderSide,
    pub quantity: f64,
    pub price: Option<f64>,
    pub status: OrderStatus,
    pub filled_quantity: f64,
    pub filled_price: Option<f64>,
    pub created_at: DateTime<Utc>,
    pub filled_at: Option<DateTime<Utc>>,
}

impl Order {
    /// Create a new market order
    pub fn market(id: String, symbol: String, side: OrderSide, quantity: f64) -> Self {
        Self {
            id,
            symbol,
            order_type: OrderType::Market,
            side,
            quantity,
            price: None,
            status: OrderStatus::Pending,
            filled_quantity: 0.0,
            filled_price: None,
            created_at: Utc::now(),
            filled_at: None,
        }
    }

    /// Create a new limit order
    pub fn limit(
        id: String,
        symbol: String,
        side: OrderSide,
        quantity: f64,
        price: f64,
    ) -> Self {
        Self {
            id,
            symbol,
            order_type: OrderType::Limit,
            side,
            quantity,
            price: Some(price),
            status: OrderStatus::Pending,
            filled_quantity: 0.0,
            filled_price: None,
            created_at: Utc::now(),
            filled_at: None,
        }
    }

    /// Get total notional value
    pub fn notional_value(&self) -> Option<f64> {
        self.filled_price
            .map(|price| price * self.filled_quantity)
            .or_else(|| self.price.map(|price| price * self.quantity))
    }

    /// Get average fill price
    pub fn average_fill_price(&self) -> Option<f64> {
        if self.filled_quantity > 0.0 {
            self.filled_price
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_market_order() {
        let order = Order::market(
            "order-1".to_string(),
            "AAPL".to_string(),
            OrderSide::Buy,
            100.0,
        );

        assert_eq!(order.symbol, "AAPL");
        assert_eq!(order.quantity, 100.0);
        assert_eq!(order.order_type, OrderType::Market);
        assert_eq!(order.status, OrderStatus::Pending);
    }

    #[test]
    fn creates_limit_order() {
        let order = Order::limit(
            "order-2".to_string(),
            "GOOGL".to_string(),
            OrderSide::Sell,
            50.0,
            2800.0,
        );

        assert_eq!(order.symbol, "GOOGL");
        assert_eq!(order.price, Some(2800.0));
        assert_eq!(order.order_type, OrderType::Limit);
    }

    #[test]
    fn calculates_notional_value() {
        let mut order = Order::market(
            "order-3".to_string(),
            "TSLA".to_string(),
            OrderSide::Buy,
            10.0,
        );
        order.filled_price = Some(250.0);
        order.filled_quantity = 10.0;

        assert_eq!(order.notional_value(), Some(2500.0));
    }
}
