//! What can go wrong sending a notification.

/// Why a push could not be delivered.
#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    /// The deployment is misconfigured — a missing or malformed VAPID key.
    #[error("push is not configured: {0}")]
    Config(String),

    /// The stored subscription is unusable. Distinct from [`Self::Expired`]:
    /// this one never worked, so it is a bug or a corrupt row rather than a
    /// user uninstalling the app.
    #[error("subscription is malformed: {0}")]
    Subscription(String),

    #[error("encryption failed: {0}")]
    Crypto(String),

    #[error("payload is {len} bytes, and at most {max} fit in one record")]
    PayloadTooLarge { len: usize, max: usize },

    /// The push service says this subscription is gone — the user cleared site
    /// data, uninstalled, or revoked permission. The caller should delete it
    /// rather than retry; a retry loop against a dead endpoint is how a push
    /// sender gets rate limited.
    #[error("subscription has expired and should be removed")]
    Expired,

    /// The push service refused. Carries its status so a caller can tell a
    /// rate limit from a bad request.
    #[error("push service returned {status}: {body}")]
    Rejected { status: u16, body: String },

    #[error("could not reach the push service: {0}")]
    Transport(String),
}

pub type Result<T> = std::result::Result<T, NotifyError>;
