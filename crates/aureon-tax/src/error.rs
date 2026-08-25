//! What can go wrong computing a tax figure.

use chrono::{DateTime, Utc};

/// Why a figure could not be produced.
///
/// Every variant names something a user can act on. A tax report that fails
/// with "internal error" is one nobody can file, so the errors here are
/// written to be read by the person who has to fix the data.
#[derive(Debug, thiserror::Error)]
pub enum TaxError {
    /// No price was known within a usable distance of the transaction.
    ///
    /// Deliberately not a zero: an unpriceable disposal treated as zero
    /// proceeds becomes a total loss, and an unpriceable acquisition becomes
    /// free money. Both look plausible on a summary page.
    #[error("no price for {asset} in {quote} near {at}")]
    MissingPrice {
        asset: String,
        quote: String,
        at: DateTime<Utc>,
    },

    /// The transaction is missing something the arithmetic needs.
    #[error("{0}")]
    Incomplete(String),

    /// The source file could not be read as the format it claimed to be.
    #[error("could not read this file: {0}")]
    Import(String),

    /// A holding went negative, which means the history has a hole in it.
    #[error("more {asset} was disposed of than was ever acquired — a deposit is probably missing")]
    Oversold { asset: String },
}

pub type TaxResult<T> = std::result::Result<T, TaxError>;
