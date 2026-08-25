//! Broker error types

use std::fmt;

#[derive(Debug, Clone)]
pub enum BrokerError {
    ConnectionFailed(String),
    OrderNotFound(String),
    OrderRejected(String),
    InsufficientFunds(String),
    InvalidOrder(String),
    UnsupportedBroker(String),
    Unknown(String),
}

impl fmt::Display for BrokerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConnectionFailed(msg) => write!(f, "Connection failed: {}", msg),
            Self::OrderNotFound(id) => write!(f, "Order not found: {}", id),
            Self::OrderRejected(reason) => write!(f, "Order rejected: {}", reason),
            Self::InsufficientFunds(msg) => write!(f, "Insufficient funds: {}", msg),
            Self::InvalidOrder(msg) => write!(f, "Invalid order: {}", msg),
            Self::UnsupportedBroker(name) => write!(f, "Unsupported broker: {}", name),
            Self::Unknown(msg) => write!(f, "Unknown error: {}", msg),
        }
    }
}

impl std::error::Error for BrokerError {}

pub type Result<T> = std::result::Result<T, BrokerError>;
