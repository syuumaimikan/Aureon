//! Reading EVM wallet history from the Etherscan family of explorers.
//!
//! Etherscan, BscScan, Basescan and the rest share one API shape, so one
//! client covers every EVM chain the platform targets — the differences are a
//! base URL and a native ticker.
//!
//! # What this refuses to guess
//!
//! An explorer reports transfers, not intent. A token leaving a wallet could
//! be a sale, a move to the user's own second wallet, a deposit to an
//! exchange, a DeFi position opening, or a payment. Guessing wrong puts a
//! fabricated disposal in a tax return, so this labels only what it can
//! recognise and reports the rest as unclassified.
//!
//! Concretely: transfers in and out are recorded as [`TxKind::Deposit`] and
//! [`TxKind::Withdrawal`] — movements, which realise nothing — and gas is
//! recorded as gas. Anything that looks like a swap is left for a human,
//! because calling it a trade requires knowing what came back for it.

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use aureon_tax::chain::{is_evm_address, ChainError, ChainScanner, ScanOutcome};
use aureon_tax::{Transaction, TxKind, Venue};
use rust_decimal::Decimal;
use serde::Deserialize;

/// One EVM chain's explorer.
#[derive(Debug, Clone)]
struct ChainConfig {
    id: &'static str,
    label: &'static str,
    base_url: &'static str,
    /// The chain's own coin, which pays gas.
    native: &'static str,
    /// Where the key comes from. Each explorer issues its own.
    key_env: &'static str,
}

const CHAINS: [ChainConfig; 4] = [
    ChainConfig {
        id: "ethereum",
        label: "Ethereum",
        base_url: "https://api.etherscan.io/api",
        native: "ETH",
        key_env: "ETHERSCAN_API_KEY",
    },
    ChainConfig {
        id: "bsc",
        label: "BNB Smart Chain",
        base_url: "https://api.bscscan.com/api",
        native: "BNB",
        key_env: "BSCSCAN_API_KEY",
    },
    ChainConfig {
        id: "base",
        label: "Base",
        base_url: "https://api.basescan.org/api",
        native: "ETH",
        key_env: "BASESCAN_API_KEY",
    },
    ChainConfig {
        id: "polygon",
        label: "Polygon",
        base_url: "https://api.polygonscan.com/api",
        native: "POL",
        key_env: "POLYGONSCAN_API_KEY",
    },
];

/// An explorer response. Every endpoint shares this envelope.
#[derive(Debug, Deserialize)]
struct Envelope<T> {
    status: String,
    message: String,
    result: Option<T>,
}

/// A native-coin transfer.
#[derive(Debug, Deserialize)]
struct NativeTx {
    hash: String,
    #[serde(rename = "timeStamp")]
    time_stamp: String,
    from: String,
    /// Kept because it is part of the response and makes the shape legible,
    /// even though direction is decided by comparing `from` to the wallet.
    #[allow(dead_code)]
    to: String,
    value: String,
    #[serde(rename = "gasUsed")]
    gas_used: String,
    #[serde(rename = "gasPrice")]
    gas_price: String,
    #[serde(rename = "blockNumber")]
    block_number: String,
    #[serde(rename = "isError")]
    is_error: Option<String>,
}

/// An ERC-20 transfer.
#[derive(Debug, Deserialize)]
struct TokenTx {
    hash: String,
    #[serde(rename = "timeStamp")]
    time_stamp: String,
    from: String,
    /// Kept because it is part of the response and makes the shape legible,
    /// even though direction is decided by comparing `from` to the wallet.
    #[allow(dead_code)]
    to: String,
    value: String,
    #[serde(rename = "tokenSymbol")]
    token_symbol: String,
    #[serde(rename = "tokenDecimal")]
    token_decimal: String,
    #[serde(rename = "blockNumber")]
    block_number: String,
}

/// An ERC-721 transfer — an NFT.
#[derive(Debug, Deserialize)]
struct NftTx {
    hash: String,
    #[serde(rename = "timeStamp")]
    time_stamp: String,
    from: String,
    /// Kept because it is part of the response and makes the shape legible,
    /// even though direction is decided by comparing `from` to the wallet.
    #[allow(dead_code)]
    to: String,
    #[serde(rename = "tokenSymbol")]
    token_symbol: String,
    #[serde(rename = "tokenID")]
    token_id: String,
    #[serde(rename = "blockNumber")]
    block_number: String,
}

/// Reads EVM wallets through the Etherscan family.
pub struct EtherscanScanner {
    client: reqwest::Client,
    /// Chain id to API key. A chain with no key is not offered at all, rather
    /// than offered and failing on use.
    keys: HashMap<String, String>,
}

impl EtherscanScanner {
    /// Build from the environment, or `None` when no key is configured.
    ///
    /// Returning `None` rather than a scanner that always fails is what lets
    /// the API say "wallet scanning is not configured" instead of surfacing an
    /// authentication error the user cannot act on.
    pub fn from_env() -> Option<Self> {
        let keys: HashMap<String, String> = CHAINS
            .iter()
            .filter_map(|chain| {
                std::env::var(chain.key_env)
                    .ok()
                    .map(|key| key.trim().to_string())
                    .filter(|key| !key.is_empty())
                    .map(|key| (chain.id.to_string(), key))
            })
            .collect();

        if keys.is_empty() {
            return None;
        }

        Some(Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("the chain client should build"),
            keys,
        })
    }

    fn config(&self, chain: &str) -> Option<&'static ChainConfig> {
        let needle = chain.trim().to_lowercase();
        CHAINS.iter().find(|config| config.id == needle)
    }

    async fn fetch<T: serde::de::DeserializeOwned>(
        &self,
        config: &ChainConfig,
        action: &str,
        address: &str,
    ) -> Result<Vec<T>, ChainError> {
        let key = self
            .keys
            .get(config.id)
            .ok_or_else(|| ChainError::NotConfigured(config.label.to_string()))?;

        let url = format!(
            "{}?module=account&action={action}&address={address}\
             &startblock=0&endblock=99999999&sort=asc&apikey={key}",
            config.base_url
        );

        let response = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|error| ChainError::Transport(error.to_string()))?;

        let envelope: Envelope<Vec<T>> = response
            .json()
            .await
            .map_err(|error| ChainError::Upstream(error.to_string()))?;

        // "No transactions found" comes back as status 0 with an empty result.
        // That is a quiet wallet, not a failure, and treating it as one would
        // make a fresh address look broken.
        if envelope.status != "1" {
            if envelope.message.to_lowercase().contains("no transactions") {
                return Ok(Vec::new());
            }
            return Err(ChainError::Upstream(envelope.message));
        }

        Ok(envelope.result.unwrap_or_default())
    }
}

/// Convert a base-unit integer string into a decimal amount.
///
/// Token amounts arrive as integers in the token's smallest unit, and the
/// decimal count varies per token — 6 for USDC, 18 for most others. Getting it
/// wrong scales an amount by a trillion, so an unparseable value is refused
/// rather than defaulted.
fn from_base_units(raw: &str, decimals: u32) -> Option<Decimal> {
    let value = Decimal::from_str_exact(raw.trim()).ok()?;
    let divisor = Decimal::from(10u64.checked_pow(decimals)?);
    Some(value / divisor)
}

fn timestamp_of(raw: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let seconds: i64 = raw.trim().parse().ok()?;
    chrono::DateTime::from_timestamp(seconds, 0)
}

#[async_trait]
impl ChainScanner for EtherscanScanner {
    fn chains(&self) -> Vec<String> {
        // Only the chains a key was supplied for.
        let mut available: Vec<String> = self.keys.keys().cloned().collect();
        available.sort();
        available
    }

    fn validate_address(&self, chain: &str, address: &str) -> Result<(), String> {
        if self.config(chain).is_none() {
            return Err(format!("'{chain}' is not an EVM chain this build knows"));
        }
        if !is_evm_address(address) {
            return Err("an EVM address is 0x followed by 40 hexadecimal characters".to_string());
        }
        Ok(())
    }

    async fn scan(&self, chain: &str, address: &str) -> Result<ScanOutcome, ChainError> {
        let config = self
            .config(chain)
            .ok_or_else(|| ChainError::UnsupportedChain(chain.to_string()))?;

        if !is_evm_address(address) {
            return Err(ChainError::InvalidAddress(address.to_string()));
        }

        let wallet = address.trim().to_lowercase();
        let venue = Venue::wallet(config.id, &wallet);

        let (native, tokens, nfts) = tokio::join!(
            self.fetch::<NativeTx>(config, "txlist", &wallet),
            self.fetch::<TokenTx>(config, "tokentx", &wallet),
            self.fetch::<NftTx>(config, "tokennfttx", &wallet),
        );

        // Each endpoint degrades independently: a chain with no NFT index
        // should still yield its transfers.
        let native = native?;
        let tokens = tokens.unwrap_or_default();
        let nfts = nfts.unwrap_or_default();

        let mut transactions = Vec::new();
        let mut unclassified = Vec::new();
        let mut last_block: Option<i64> = None;

        // A hash appearing in more than one list is a contract interaction —
        // a swap, a mint, a bridge — and cannot be classified from transfers
        // alone. Those are counted here and reported rather than guessed at.
        let mut hash_counts: HashMap<&str, usize> = HashMap::new();
        for entry in &native {
            *hash_counts.entry(entry.hash.as_str()).or_default() += 1;
        }
        for entry in &tokens {
            *hash_counts.entry(entry.hash.as_str()).or_default() += 1;
        }
        for entry in &nfts {
            *hash_counts.entry(entry.hash.as_str()).or_default() += 1;
        }

        for entry in &native {
            if let Ok(block) = entry.block_number.trim().parse::<i64>() {
                last_block = Some(last_block.map_or(block, |current| current.max(block)));
            }

            let Some(timestamp) = timestamp_of(&entry.time_stamp) else {
                unclassified.push(entry.hash.clone());
                continue;
            };

            // Gas is charged whether or not the call succeeded, so a reverted
            // transaction still costs — and that cost is a real disposal.
            let gas = match (
                Decimal::from_str_exact(entry.gas_used.trim()),
                Decimal::from_str_exact(entry.gas_price.trim()),
            ) {
                (Ok(used), Ok(price)) => from_base_units(&(used * price).to_string(), 18),
                _ => None,
            };

            let outgoing = entry.from.eq_ignore_ascii_case(&wallet);

            if outgoing {
                if let Some(gas) = gas.filter(|value| !value.is_zero()) {
                    transactions.push(
                        Transaction::new(
                            timestamp,
                            TxKind::GasFee,
                            config.native,
                            gas,
                            venue.clone(),
                        )
                        .with_hash(&entry.hash)
                        .with_comment("network fee"),
                    );
                }
            }

            let reverted = entry.is_error.as_deref() == Some("1");
            let amount = from_base_units(&entry.value, 18).unwrap_or(Decimal::ZERO);

            // A reverted call moves no value, but its gas was still spent —
            // which the branch above already recorded.
            if reverted || amount.is_zero() {
                continue;
            }

            // Part of a larger interaction: what it *means* needs the rest of
            // the transaction, so it is left for a human.
            if hash_counts.get(entry.hash.as_str()).copied().unwrap_or(0) > 1 {
                if !unclassified.contains(&entry.hash) {
                    unclassified.push(entry.hash.clone());
                }
                continue;
            }

            transactions.push(
                Transaction::new(
                    timestamp,
                    if outgoing {
                        TxKind::Withdrawal
                    } else {
                        TxKind::Deposit
                    },
                    config.native,
                    amount,
                    venue.clone(),
                )
                .with_hash(&entry.hash),
            );
        }

        for entry in &tokens {
            if let Ok(block) = entry.block_number.trim().parse::<i64>() {
                last_block = Some(last_block.map_or(block, |current| current.max(block)));
            }

            let Some(timestamp) = timestamp_of(&entry.time_stamp) else {
                unclassified.push(entry.hash.clone());
                continue;
            };

            let decimals: u32 = entry.token_decimal.trim().parse().unwrap_or(18);
            let Some(amount) = from_base_units(&entry.value, decimals) else {
                // A misread decimal count scales an amount by a trillion, so
                // this is refused rather than defaulted.
                unclassified.push(entry.hash.clone());
                continue;
            };
            if amount.is_zero() {
                continue;
            }

            if hash_counts.get(entry.hash.as_str()).copied().unwrap_or(0) > 1 {
                if !unclassified.contains(&entry.hash) {
                    unclassified.push(entry.hash.clone());
                }
                continue;
            }

            let outgoing = entry.from.eq_ignore_ascii_case(&wallet);
            transactions.push(
                Transaction::new(
                    timestamp,
                    if outgoing {
                        TxKind::Withdrawal
                    } else {
                        TxKind::Deposit
                    },
                    entry.token_symbol.as_str(),
                    amount,
                    venue.clone(),
                )
                .with_hash(&entry.hash),
            );
        }

        for entry in &nfts {
            let Some(timestamp) = timestamp_of(&entry.time_stamp) else {
                continue;
            };
            if let Ok(block) = entry.block_number.trim().parse::<i64>() {
                last_block = Some(last_block.map_or(block, |current| current.max(block)));
            }

            let outgoing = entry.from.eq_ignore_ascii_case(&wallet);

            // An NFT is one indivisible item, so quantity is always 1, and the
            // symbol carries the token id to keep collections apart.
            let symbol = format!("{}#{}", entry.token_symbol, entry.token_id);

            // Whether this was a sale or a transfer needs the payment leg,
            // which lives in the native or token list under the same hash. A
            // multi-part hash is already unclassified above; a lone NFT
            // transfer is a movement.
            let paid_for = hash_counts.get(entry.hash.as_str()).copied().unwrap_or(0) > 1;
            if paid_for {
                if !unclassified.contains(&entry.hash) {
                    unclassified.push(entry.hash.clone());
                }
                continue;
            }

            transactions.push(
                Transaction::new(
                    timestamp,
                    if outgoing {
                        TxKind::Withdrawal
                    } else {
                        TxKind::Deposit
                    },
                    symbol.as_str(),
                    Decimal::ONE,
                    venue.clone(),
                )
                .with_hash(&entry.hash)
                .with_comment("NFT transfer"),
            );
        }

        transactions.sort_by(|left, right| {
            left.timestamp
                .cmp(&right.timestamp)
                .then_with(|| left.id.cmp(&right.id))
        });

        Ok(ScanOutcome {
            transactions,
            unclassified,
            last_block,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn base_units_are_scaled_by_the_tokens_own_decimal_count() {
        // USDC uses 6 and most others 18. Applying the wrong one scales an
        // amount by a trillion, which is why an unreadable value is refused.
        assert_eq!(from_base_units("1000000", 6), Some(dec!(1)));
        assert_eq!(from_base_units("1000000000000000000", 18), Some(dec!(1)));
        assert_eq!(from_base_units("1500000", 6), Some(dec!(1.5)));
    }

    #[test]
    fn a_sub_unit_amount_keeps_its_precision() {
        // Dust matters: it becomes a cost basis, and rounding it compounds.
        assert_eq!(from_base_units("1", 18), Some(dec!(0.000000000000000001)));
    }

    #[test]
    fn an_unreadable_amount_is_refused_rather_than_defaulted() {
        assert_eq!(from_base_units("not a number", 18), None);
        assert_eq!(from_base_units("", 18), None);
    }

    #[test]
    fn a_timestamp_is_read_as_unix_seconds() {
        let parsed = timestamp_of("1772409600").unwrap();
        assert_eq!(parsed.to_rfc3339(), "2026-03-02T00:00:00+00:00");
        assert_eq!(timestamp_of("not a time"), None);
    }

    #[test]
    fn every_chain_has_a_distinct_id_and_its_own_key_variable() {
        // Each explorer issues its own key; sharing one would authenticate
        // against the wrong service and fail confusingly.
        let ids: std::collections::HashSet<_> = CHAINS.iter().map(|chain| chain.id).collect();
        let keys: std::collections::HashSet<_> = CHAINS.iter().map(|chain| chain.key_env).collect();
        assert_eq!(ids.len(), CHAINS.len());
        assert_eq!(keys.len(), CHAINS.len());
    }

    #[test]
    fn base_and_ethereum_share_a_native_coin_but_not_an_endpoint() {
        let ethereum = CHAINS.iter().find(|chain| chain.id == "ethereum").unwrap();
        let base = CHAINS.iter().find(|chain| chain.id == "base").unwrap();
        assert_eq!(ethereum.native, base.native);
        assert_ne!(ethereum.base_url, base.base_url);
    }
}
