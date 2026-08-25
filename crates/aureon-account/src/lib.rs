//! Accounts, sessions, and the per-user data that syncs across devices.
//!
//! Favourites, the AI watchlist, alert thresholds, and display preferences all
//! belong to an account rather than to a device. Sync is not a feature this
//! crate implements — it falls out of a phone and a desktop reading the same
//! account from the same server.
//!
//! # Security posture
//!
//! * Passwords are hashed with Argon2id and never stored, logged, or
//!   serialized. [`Account`] skips the digest entirely, so a handler cannot
//!   leak it by forgetting a redaction step.
//! * Sessions are opaque server-side tokens, hashed at rest, rather than JWTs.
//!   Signing out a lost phone has to take effect immediately, and it only can
//!   if the server holds the list.
//! * Sign-in returns the same error and costs the same time whether the
//!   account exists or not.
//!
//! ```
//! use std::sync::Arc;
//! use aureon_account::{AccountService, InMemoryAccountStore};
//!
//! # tokio_test::block_on(async {
//! let service = AccountService::new(Arc::new(InMemoryAccountStore::new()));
//! let signed_in = service
//!     .register("person@example.com", "Person", "the quiet ferry at dawn", "Desktop")
//!     .await
//!     .expect("registration should succeed");
//!
//! assert!(service.authenticate(&signed_in.token).await.is_ok());
//! # });
//! ```

pub mod alerts;
pub mod appearance;
pub mod credentials;
pub mod error;
pub mod model;
pub mod notifications;
pub mod service;
pub mod session;

pub use alerts::{Alert, AlertDetector, AlertKind, MarketSnapshot, Severity};
pub use appearance::{
    Appearance, Density, PriceColors, Theme, KNOWN_PANELS, MAX_FONT_SIZE, MIN_FONT_SIZE,
};
pub use credentials::{
    hash_password, validate_password_strength, verify_password, PasswordHashString, SessionToken,
    MAX_PASSWORD_LENGTH, MIN_PASSWORD_LENGTH,
};
pub use error::{AccountError, Result};
pub use model::{
    normalize_email, Account, AccountSettings, AlertSettings, InstrumentRef,
    DEFAULT_AI_WATCHLIST_LIMIT, MAX_AI_WATCHLIST_LIMIT, MAX_FAVORITES,
};
pub use notifications::{InMemoryNotificationStore, NotificationStore, PushSubscription};
pub use service::{AccountService, AccountStore, InMemoryAccountStore, SignInResult};
pub use session::{Session, SessionSummary, DEFAULT_SESSION_DAYS};

pub fn account_subsystem_ready() -> bool {
    true
}
