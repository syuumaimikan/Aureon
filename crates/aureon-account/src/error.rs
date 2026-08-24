use thiserror::Error;

/// Why an account operation failed.
///
/// [`Self::InvalidCredentials`] is deliberately vague and is returned for both
/// a wrong password and a missing account, so the sign-in endpoint cannot be
/// used to discover which addresses are registered.
#[derive(Debug, Error)]
pub enum AccountError {
    #[error("email or password is incorrect")]
    InvalidCredentials,

    #[error("that email is already registered")]
    EmailTaken,

    #[error("account not found")]
    NotFound,

    #[error("session is not valid")]
    InvalidSession,

    #[error("session has expired")]
    SessionExpired,

    #[error("password is not strong enough: {0}")]
    WeakPassword(String),

    #[error("{0}")]
    LimitReached(String),

    #[error("invalid input: {0}")]
    Invalid(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("cryptography error: {0}")]
    Crypto(String),
}

pub type Result<T> = std::result::Result<T, AccountError>;
