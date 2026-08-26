//! Read-only exchange API access.
//!
//! Pulls a trading history straight from an exchange rather than waiting for
//! someone to download a CSV. The result goes through the same normalisation
//! as an import, so a synced transaction and an imported one are the same row
//! — including its content-derived id, which is what stops a user who does
//! both from double-counting the year.
//!
//! # Read-only, and checked
//!
//! Nothing here places an order or withdraws, and a key that *could* withdraw
//! is refused rather than accepted with a warning. See [`credentials`] for
//! how keys are stored and [`signing`] for why each signature scheme is
//! tested against a published example rather than against the network.

pub mod credentials;
pub mod error;
pub mod signing;
pub mod store;
pub mod stream;
pub mod sync;
pub mod venues;

pub use credentials::{CredentialSummary, Credentials, Vault};
pub use error::{ExchangeError, Result};
pub use store::{CredentialStore, InMemoryCredentialStore, StoredCredential};
pub use stream::{binance_pair, LivePrices, LiveQuote};
pub use sync::{ExchangeConnector, SyncOutcome};
pub use venues::{connector_for, supported, VenueInfo};
