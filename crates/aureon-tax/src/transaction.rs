//! What happened, in a form the cost-basis engine can reason about.
//!
//! Exchanges and blockchains describe the same event a dozen different ways.
//! This is the one shape everything is normalised into before any arithmetic
//! happens, so a Binance CSV, a bitFlyer export and an Ethereum transaction
//! that all amount to "sold 0.1 BTC for JPY" produce the same three numbers.
//!
//! # The one rule that matters
//!
//! A transaction records **quantities and assets**, not a JPY value. The JPY
//! value is looked up from the price at the timestamp, because that is what
//! the tax authority's method requires and because an exchange's own reported
//! value is often in USD, often rounded, and sometimes absent. Storing a value
//! the venue happened to print would silently make the whole calculation
//! depend on which venue a trade went through.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// An asset ticker, normalised.
///
/// A newtype rather than a `String` because the whole engine keys holdings by
/// it, and `btc` versus `BTC` arriving from two exchanges would silently
/// produce two separate holdings with two separate cost bases.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Asset(String);

impl Asset {
    pub fn new(ticker: &str) -> Self {
        Self(ticker.trim().to_uppercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// True for the fiat currency the books are kept in.
    ///
    /// Fiat is not an asset with a cost basis; it is the unit everything else
    /// is measured in, so acquiring or disposing of it is not a taxable event.
    pub fn is_base_fiat(&self, base: &Asset) -> bool {
        self == base
    }
}

impl std::fmt::Display for Asset {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<&str> for Asset {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// What kind of event this was.
///
/// The variants are grouped by what they do to the books, not by what an
/// exchange calls them, because that is what determines the arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TxKind {
    // ---- acquisitions and disposals -------------------------------------
    /// Bought crypto with fiat. Acquisition only — not taxable.
    Buy,
    /// Sold crypto for fiat. A disposal.
    Sell,
    /// Swapped one crypto for another.
    ///
    /// A disposal of the outgoing asset *and* an acquisition of the incoming
    /// one. This is the event most people are surprised by: no fiat moved, but
    /// the gain on the asset given up is realised.
    Trade,

    // ---- movements that are not disposals --------------------------------
    /// Crypto arriving from outside — from another of the user's own wallets,
    /// or an exchange deposit. Not a disposal; the cost basis travels with it.
    Deposit,
    /// Crypto leaving to somewhere the user still controls. Not a disposal.
    Withdrawal,

    // ---- income ----------------------------------------------------------
    /// Staking reward. Income at the value when received; that value also
    /// becomes its cost basis, so it is not taxed twice on sale.
    Staking,
    /// Lending interest.
    Lending,
    /// Airdropped tokens.
    Airdrop,
    /// Mining proceeds.
    Mining,
    /// Exchange bonus, referral, or campaign payout.
    Bonus,

    // ---- costs -----------------------------------------------------------
    /// A standalone fee not attached to a trade.
    Fee,
    /// Network gas. Its own variant because it is the single most common
    /// entry in an on-chain history and users expect to see it named.
    GasFee,

    // ---- NFTs -------------------------------------------------------------
    /// Bought an NFT, paying in crypto. The crypto spent is a disposal.
    NftBuy,
    /// Sold an NFT for crypto.
    NftSell,

    // ---- lost or given away ------------------------------------------------
    /// Sent to someone else. A disposal at market value in most regimes.
    Gift,
    /// Irrecoverable — a failed bridge, a burned token, a lost key.
    Lost,
}

impl TxKind {
    /// Whether this disposes of the outgoing asset, realising a gain or loss.
    pub fn is_disposal(&self) -> bool {
        matches!(
            self,
            Self::Sell
                | Self::Trade
                | Self::Fee
                | Self::GasFee
                | Self::NftBuy
                | Self::Gift
                | Self::Lost
        )
    }

    /// Whether the incoming asset is taxable income at the moment it arrives.
    pub fn is_income(&self) -> bool {
        matches!(
            self,
            Self::Staking | Self::Lending | Self::Airdrop | Self::Mining | Self::Bonus
        )
    }

    /// Whether this only moves assets the user already owns.
    ///
    /// Movements must not touch the cost basis. Treating a withdrawal to one's
    /// own wallet as a sale — and the matching deposit as a purchase — is the
    /// classic way a crypto tax report invents an enormous phantom gain.
    pub fn is_movement(&self) -> bool {
        matches!(self, Self::Deposit | Self::Withdrawal)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
            Self::Trade => "trade",
            Self::Deposit => "deposit",
            Self::Withdrawal => "withdrawal",
            Self::Staking => "staking",
            Self::Lending => "lending",
            Self::Airdrop => "airdrop",
            Self::Mining => "mining",
            Self::Bonus => "bonus",
            Self::Fee => "fee",
            Self::GasFee => "gas_fee",
            Self::NftBuy => "nft_buy",
            Self::NftSell => "nft_sell",
            Self::Gift => "gift",
            Self::Lost => "lost",
        }
    }
}

impl std::str::FromStr for TxKind {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        // Accepts the spellings exchanges actually use, so an import does not
        // fail on a synonym.
        match value
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-'], "_")
            .as_str()
        {
            "buy" | "purchase" => Ok(Self::Buy),
            "sell" | "sale" => Ok(Self::Sell),
            "trade" | "swap" | "convert" | "exchange" => Ok(Self::Trade),
            "deposit" | "transfer_in" | "receive" => Ok(Self::Deposit),
            "withdrawal" | "withdraw" | "transfer_out" | "send" => Ok(Self::Withdrawal),
            "staking" | "stake" | "staking_reward" | "reward" => Ok(Self::Staking),
            "lending" | "interest" | "lending_reward" => Ok(Self::Lending),
            "airdrop" => Ok(Self::Airdrop),
            "mining" => Ok(Self::Mining),
            "bonus" | "referral" | "campaign" => Ok(Self::Bonus),
            "fee" | "commission" => Ok(Self::Fee),
            "gas_fee" | "gas" | "network_fee" => Ok(Self::GasFee),
            "nft_buy" | "nft_purchase" => Ok(Self::NftBuy),
            "nft_sell" | "nft_sale" => Ok(Self::NftSell),
            "gift" | "donation" => Ok(Self::Gift),
            "lost" | "burn" | "burned" => Ok(Self::Lost),
            _ => Err(()),
        }
    }
}

/// Where a transaction came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Venue {
    /// `bitflyer`, `binance`, `ethereum:0xabc…`.
    pub id: String,
    /// What to show a person.
    pub label: String,
    pub kind: VenueKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VenueKind {
    Exchange,
    Wallet,
    /// Entered by hand, or imported from a custom file.
    Manual,
}

impl Venue {
    pub fn exchange(id: &str) -> Self {
        Self {
            id: id.trim().to_lowercase(),
            label: id.trim().to_string(),
            kind: VenueKind::Exchange,
        }
    }

    pub fn wallet(chain: &str, address: &str) -> Self {
        let address = address.trim().to_lowercase();
        Self {
            id: format!("{}:{address}", chain.trim().to_lowercase()),
            // Addresses are unreadable in full; the ends are what people
            // recognise, and the middle carries no meaning for a human.
            label: format!(
                "{} {}…{}",
                chain.trim(),
                address.chars().take(6).collect::<String>(),
                address
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            ),
            kind: VenueKind::Wallet,
        }
    }

    pub fn manual() -> Self {
        Self {
            id: "manual".to_string(),
            label: "Manual entry".to_string(),
            kind: VenueKind::Manual,
        }
    }
}

/// One normalised event.
///
/// The `base`/`quote` naming follows the trading convention: base is the asset
/// the transaction is *about*, quote is what was paid or received for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transaction {
    /// Stable across re-imports of the same source row, so importing a CSV
    /// twice does not double-count. See [`Transaction::fingerprint`].
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub kind: TxKind,

    /// The asset acquired, disposed of, or moved.
    pub base_asset: Asset,
    /// How much of it. Always positive; direction comes from `kind`.
    pub base_amount: Decimal,

    /// What was paid or received. `None` for movements, income and fees,
    /// which have only one side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote_asset: Option<Asset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote_amount: Option<Decimal>,

    /// A fee charged as part of this transaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee_asset: Option<Asset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee_amount: Option<Decimal>,

    pub venue: Venue,

    /// The on-chain transaction, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx_hash: Option<String>,

    /// The user's own note.
    #[serde(default)]
    pub comment: String,

    /// Set by an importer when the source row could not be fully understood,
    /// so a review screen can list exactly what needs a human.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl Transaction {
    /// A minimal transaction, for building up in tests and importers.
    pub fn new(
        timestamp: DateTime<Utc>,
        kind: TxKind,
        base_asset: impl Into<Asset>,
        base_amount: Decimal,
        venue: Venue,
    ) -> Self {
        let base_asset = base_asset.into();
        let mut transaction = Self {
            id: String::new(),
            timestamp,
            kind,
            base_asset,
            base_amount,
            quote_asset: None,
            quote_amount: None,
            fee_asset: None,
            fee_amount: None,
            venue,
            tx_hash: None,
            comment: String::new(),
            warnings: Vec::new(),
        };
        transaction.id = transaction.fingerprint();
        transaction
    }

    pub fn with_quote(mut self, asset: impl Into<Asset>, amount: Decimal) -> Self {
        self.quote_asset = Some(asset.into());
        self.quote_amount = Some(amount);
        self.id = self.fingerprint();
        self
    }

    pub fn with_fee(mut self, asset: impl Into<Asset>, amount: Decimal) -> Self {
        self.fee_asset = Some(asset.into());
        self.fee_amount = Some(amount);
        self.id = self.fingerprint();
        self
    }

    pub fn with_hash(mut self, hash: &str) -> Self {
        self.tx_hash = Some(hash.trim().to_lowercase());
        self.id = self.fingerprint();
        self
    }

    pub fn with_comment(mut self, comment: &str) -> Self {
        self.comment = comment.to_string();
        self
    }

    /// A deterministic id derived from what the transaction *is*.
    ///
    /// Importing the same CSV twice is something people do — after a failed
    /// upload, or to pick up new rows — and a random id would double every
    /// existing transaction and every gain computed from it. Deriving the id
    /// from the content means a re-import overwrites rather than duplicates.
    ///
    /// The comment is excluded on purpose: editing a note must not make a
    /// transaction look like a different one.
    pub fn fingerprint(&self) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        self.timestamp.timestamp_millis().hash(&mut hasher);
        self.kind.hash(&mut hasher);
        self.base_asset.hash(&mut hasher);
        self.base_amount.to_string().hash(&mut hasher);
        self.quote_asset.hash(&mut hasher);
        self.quote_amount
            .map(|value| value.to_string())
            .hash(&mut hasher);
        self.fee_asset.hash(&mut hasher);
        self.fee_amount
            .map(|value| value.to_string())
            .hash(&mut hasher);
        self.venue.id.hash(&mut hasher);
        self.tx_hash.hash(&mut hasher);

        format!("{:016x}", hasher.finish())
    }

    /// Everything wrong with this transaction.
    ///
    /// Returns all problems rather than the first, so an import review lists
    /// them instead of revealing one per attempt.
    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();

        if self.base_amount.is_sign_negative() {
            issues.push(
                "amount must be positive — the direction comes from the transaction type"
                    .to_string(),
            );
        }
        if self.base_asset.as_str().is_empty() {
            issues.push("an asset is required".to_string());
        }

        // A trade with nothing on the other side cannot be valued, and would
        // otherwise be silently treated as a gift of the outgoing asset.
        if matches!(self.kind, TxKind::Buy | TxKind::Sell | TxKind::Trade)
            && (self.quote_asset.is_none() || self.quote_amount.is_none())
        {
            issues.push(format!(
                "a {} needs both sides recorded",
                self.kind.as_str()
            ));
        }

        if let Some(amount) = self.quote_amount {
            if amount.is_sign_negative() {
                issues.push("the amount paid or received must be positive".to_string());
            }
        }
        if let Some(amount) = self.fee_amount {
            if amount.is_sign_negative() {
                issues.push("a fee must be positive".to_string());
            }
            if self.fee_asset.is_none() {
                issues.push("a fee amount needs a fee currency".to_string());
            }
        }

        if self.base_asset == self.quote_asset.clone().unwrap_or_else(|| Asset::new(""))
            && self.kind == TxKind::Trade
        {
            issues.push("a trade cannot have the same asset on both sides".to_string());
        }

        issues
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn tickers_are_normalised_so_two_exchanges_share_one_holding() {
        // `btc` from one venue and `BTC` from another must be the same asset,
        // or the user ends up with two holdings and two cost bases.
        assert_eq!(Asset::new("btc"), Asset::new("BTC"));
        assert_eq!(Asset::new("  eth  "), Asset::new("ETH"));
    }

    #[test]
    fn a_movement_between_your_own_wallets_is_not_a_disposal() {
        // Treating a withdrawal as a sale and the matching deposit as a
        // purchase is the classic way a crypto report invents a phantom gain.
        assert!(!TxKind::Withdrawal.is_disposal());
        assert!(!TxKind::Deposit.is_disposal());
        assert!(TxKind::Withdrawal.is_movement());
    }

    #[test]
    fn a_crypto_to_crypto_swap_is_a_disposal() {
        // No fiat moves, but the gain on the asset given up is realised. This
        // is the event most people are surprised by.
        assert!(TxKind::Trade.is_disposal());
    }

    #[test]
    fn buying_with_fiat_is_not_a_disposal() {
        assert!(!TxKind::Buy.is_disposal());
    }

    #[test]
    fn paying_a_fee_in_crypto_is_a_disposal() {
        // Spending crypto is spending crypto, whoever it goes to.
        assert!(TxKind::Fee.is_disposal());
        assert!(TxKind::GasFee.is_disposal());
    }

    #[test]
    fn rewards_are_income_rather_than_acquisitions() {
        for kind in [
            TxKind::Staking,
            TxKind::Lending,
            TxKind::Airdrop,
            TxKind::Mining,
            TxKind::Bonus,
        ] {
            assert!(kind.is_income(), "{kind:?}");
            assert!(!kind.is_disposal(), "{kind:?}");
        }
    }

    #[test]
    fn every_kind_parses_back_from_its_own_identifier() {
        for kind in [
            TxKind::Buy,
            TxKind::Sell,
            TxKind::Trade,
            TxKind::Deposit,
            TxKind::Withdrawal,
            TxKind::Staking,
            TxKind::Lending,
            TxKind::Airdrop,
            TxKind::Mining,
            TxKind::Bonus,
            TxKind::Fee,
            TxKind::GasFee,
            TxKind::NftBuy,
            TxKind::NftSell,
            TxKind::Gift,
            TxKind::Lost,
        ] {
            assert_eq!(kind.as_str().parse::<TxKind>(), Ok(kind), "{kind:?}");
        }
    }

    #[test]
    fn the_spellings_exchanges_actually_use_are_accepted() {
        // An import should not fail on a synonym.
        assert_eq!("SWAP".parse(), Ok(TxKind::Trade));
        assert_eq!("Convert".parse(), Ok(TxKind::Trade));
        assert_eq!("transfer in".parse(), Ok(TxKind::Deposit));
        assert_eq!("Staking Reward".parse(), Ok(TxKind::Staking));
        assert_eq!("network-fee".parse(), Ok(TxKind::GasFee));
        assert_eq!("nonsense".parse::<TxKind>(), Err(()));
    }

    #[test]
    fn the_same_source_row_imported_twice_keeps_one_id() {
        // People re-import after a failed upload, or to pick up new rows. A
        // random id would double every transaction and every gain from it.
        let first = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.5),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(4500000));

        let second = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.5),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(4500000));

        assert_eq!(first.id, second.id);
    }

    #[test]
    fn two_genuinely_different_transactions_do_not_collide() {
        let base = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.5),
            Venue::exchange("bitflyer"),
        );
        let later = Transaction::new(
            at("2026-03-01T09:00:01Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.5),
            Venue::exchange("bitflyer"),
        );
        let elsewhere = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.5),
            Venue::exchange("coincheck"),
        );
        let larger = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.6),
            Venue::exchange("bitflyer"),
        );

        let ids = [&base.id, &later.id, &elsewhere.id, &larger.id];
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), 4, "these are four different transactions");
    }

    #[test]
    fn editing_a_comment_does_not_change_the_identity() {
        // Otherwise adding a note would create a duplicate on the next import.
        let original = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.5),
            Venue::exchange("bitflyer"),
        );
        let annotated = original.clone().with_comment("bought the dip");
        assert_eq!(original.id, annotated.id);
    }

    #[test]
    fn a_trade_with_only_one_side_recorded_is_rejected() {
        // It cannot be valued, and would otherwise be silently treated as a
        // gift of the outgoing asset.
        let broken = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Trade,
            "ETH",
            dec!(2),
            Venue::exchange("binance"),
        );
        assert!(broken
            .validate()
            .iter()
            .any(|issue| issue.contains("both sides")));
    }

    #[test]
    fn a_negative_amount_is_rejected_rather_than_flipping_the_direction() {
        let broken = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Sell,
            "BTC",
            dec!(-1),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(9000000));
        assert!(!broken.validate().is_empty());
    }

    #[test]
    fn a_trade_of_an_asset_for_itself_is_rejected() {
        let broken = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Trade,
            "BTC",
            dec!(1),
            Venue::exchange("binance"),
        )
        .with_quote("BTC", dec!(1));
        assert!(!broken.validate().is_empty());
    }

    #[test]
    fn a_well_formed_transaction_has_nothing_to_report() {
        let good = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Sell,
            "BTC",
            dec!(0.25),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(2300000))
        .with_fee("JPY", dec!(345));
        assert!(good.validate().is_empty(), "{:?}", good.validate());
    }

    #[test]
    fn a_wallet_label_shows_the_ends_of_the_address() {
        // The middle of an address carries no meaning for a human; the ends
        // are what people actually recognise.
        let venue = Venue::wallet("ethereum", "0xAbCdEf0123456789abcdef0123456789AbCdEf01");
        assert_eq!(venue.kind, VenueKind::Wallet);
        assert!(venue.id.starts_with("ethereum:0xabcdef"));
        assert!(venue.label.contains("0xabcd"), "{}", venue.label);
        assert!(venue.label.ends_with("ef01"), "{}", venue.label);
    }

    #[test]
    fn a_transaction_survives_a_json_round_trip() {
        let original = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Trade,
            "ETH",
            dec!(1.5),
            Venue::wallet("ethereum", "0xabc"),
        )
        .with_quote("BTC", dec!(0.06))
        .with_fee("ETH", dec!(0.0021))
        .with_hash("0xDEADBEEF");

        let json = serde_json::to_string(&original).unwrap();
        assert_eq!(
            serde_json::from_str::<Transaction>(&json).unwrap(),
            original
        );
    }

    #[test]
    fn a_decimal_amount_keeps_its_precision_through_json() {
        // Satoshi-level quantities matter: rounding one here changes a cost
        // basis, and the error compounds across every later disposal.
        let original = Transaction::new(
            at("2026-03-01T09:00:00Z"),
            TxKind::Buy,
            "BTC",
            dec!(0.00000001),
            Venue::exchange("bitflyer"),
        )
        .with_quote("JPY", dec!(0.09));

        let json = serde_json::to_string(&original).unwrap();
        let parsed: Transaction = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.base_amount, dec!(0.00000001));
    }
}
