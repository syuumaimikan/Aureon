//! Reading a wallet's history off a blockchain.
//!
//! The trait lives here so the tax engine can be tested against a stub, and so
//! a deployment with no RPC key still compiles and runs — wallets simply
//! cannot be scanned, which the API says rather than failing obscurely.
//!
//! # Classification is the hard part, not fetching
//!
//! Pulling transfers is a network call. Deciding what a transfer *means* is
//! not: a token leaving a wallet might be a sale, a transfer to the user's own
//! second wallet, a deposit to an exchange, a DeFi position being opened, or
//! gas. Getting that wrong puts a fabricated disposal in a tax return.
//!
//! So the classifier is deliberately conservative. It labels what it can
//! recognise with confidence and reports the rest as unclassified, for a human
//! to resolve — rather than guessing and producing a report that looks
//! complete and is not.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::transaction::Transaction;

/// What a scan produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanOutcome {
    pub transactions: Vec<Transaction>,
    /// Transaction hashes the scanner could not classify, so a review screen
    /// can list exactly what needs a human.
    pub unclassified: Vec<String>,
    /// The block the scan reached, so a rescan resumes rather than restarting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_block: Option<i64>,
}

/// Why a scan failed.
#[derive(Debug, thiserror::Error)]
pub enum ChainError {
    #[error("'{0}' is not a chain this build can scan")]
    UnsupportedChain(String),
    #[error("'{0}' is not a valid address for this chain")]
    InvalidAddress(String),
    #[error("the block explorer refused: {0}")]
    Upstream(String),
    #[error("could not reach the block explorer: {0}")]
    Transport(String),
    #[error("no API key is configured for {0}")]
    NotConfigured(String),
}

/// Somewhere on-chain history can be read from.
#[async_trait]
pub trait ChainScanner: Send + Sync {
    /// Chains this scanner can read.
    fn chains(&self) -> Vec<String>;

    fn supports(&self, chain: &str) -> bool {
        self.chains()
            .iter()
            .any(|known| known == &chain.to_lowercase())
    }

    /// Whether an address is well-formed for a chain.
    ///
    /// Checked before a scan so a typo is caught immediately rather than
    /// coming back as an empty result that looks like an inactive wallet.
    fn validate_address(&self, chain: &str, address: &str) -> Result<(), String>;

    /// Read a wallet's history.
    async fn scan(&self, chain: &str, address: &str) -> Result<ScanOutcome, ChainError>;
}

/// An EVM address: `0x` and forty hex digits.
pub fn is_evm_address(address: &str) -> bool {
    let address = address.trim();
    address.len() == 42
        && address.starts_with("0x")
        && address[2..].chars().all(|c| c.is_ascii_hexdigit())
}

/// A Solana address: base58, 32 bytes, so 32–44 characters.
pub fn is_solana_address(address: &str) -> bool {
    const BASE58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let address = address.trim();
    (32..=44).contains(&address.len()) && address.chars().all(|c| BASE58.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_evm_address_is_forty_hex_digits_after_0x() {
        assert!(is_evm_address("0x742d35Cc6634C0532925a3b844Bc454e4438f44e"));
        // Checked before a scan so a typo comes back as an error rather than
        // an empty result that reads as an inactive wallet.
        assert!(!is_evm_address("0x742d35Cc"));
        assert!(!is_evm_address("742d35Cc6634C0532925a3b844Bc454e4438f44e"));
        assert!(!is_evm_address(
            "0xZZZd35Cc6634C0532925a3b844Bc454e4438f44e"
        ));
    }

    #[test]
    fn an_evm_address_is_accepted_in_any_case() {
        // Explorers disagree about checksum casing, and both forms are the
        // same address.
        assert!(is_evm_address("0x742D35CC6634C0532925A3B844BC454E4438F44E"));
        assert!(is_evm_address("0x742d35cc6634c0532925a3b844bc454e4438f44e"));
    }

    #[test]
    fn a_solana_address_is_base58_of_the_right_length() {
        assert!(is_solana_address(
            "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM"
        ));
        // Base58 excludes 0, O, I and l precisely so they cannot be confused.
        assert!(!is_solana_address(
            "0OIl9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL"
        ));
        assert!(!is_solana_address("tooshort"));
    }
}
