//! What can go wrong talking to an exchange.

/// Why a sync failed.
///
/// Each variant names something a user can act on. "Authentication failed" is
/// the least useful message an exchange integration can produce, so the ones
/// here say which of the several possible causes it was wherever the exchange
/// gives enough to tell.
#[derive(Debug, thiserror::Error)]
pub enum ExchangeError {
    /// The stored credential is unusable — malformed, or encrypted under a
    /// key this process does not have.
    #[error("{0}")]
    Credentials(String),

    #[error("encryption failed: {0}")]
    Crypto(String),

    /// The exchange rejected the signature or the key.
    ///
    /// Separate from a refusal for other reasons, because the fix is
    /// different: a new key rather than a changed request.
    #[error("{exchange} rejected the credentials: {detail}")]
    Unauthorized { exchange: String, detail: String },

    /// The key works but is not allowed to read what was asked for.
    #[error("{exchange} accepted the key but it lacks permission to read trade history")]
    Forbidden { exchange: String },

    /// The key can do more than this needs.
    ///
    /// Refused rather than warned about: nothing here withdraws, and holding
    /// a key that can is a liability with no upside.
    #[error(
        "that {exchange} key has withdrawal permission. Create a read-only key instead — \
         nothing here needs more, and a key that can move funds is a risk with no benefit."
    )]
    OverPrivileged { exchange: String },

    /// Rate limited. Carries the wait so a caller can back off rather than
    /// hammering into a longer ban.
    #[error("{exchange} is rate limiting; retry in about {retry_after_seconds}s")]
    RateLimited {
        exchange: String,
        retry_after_seconds: u64,
    },

    #[error("{exchange} returned an unexpected reply: {detail}")]
    Upstream { exchange: String, detail: String },

    #[error("could not reach {exchange}: {detail}")]
    Transport { exchange: String, detail: String },

    #[error("'{0}' is not an exchange this build can sync from")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, ExchangeError>;
