//! Passwords and session tokens.
//!
//! The rules this module exists to enforce:
//!
//! * **Passwords are hashed with Argon2id**, never stored or logged in the
//!   clear, and never compared with `==`.
//! * **Session tokens are hashed at rest.** A leaked database gives an
//!   attacker a table of SHA-256 digests, not a set of live sessions.
//! * **A failed login says the same thing whether the account exists or not**,
//!   and takes the same work, so the endpoint cannot be used to enumerate who
//!   has an account.
//!
//! Argon2's own verification is already constant-time over the digest, and
//! [`SessionToken::matches`] uses a constant-time comparison for the same
//! reason.

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::{AccountError, Result};

/// Shortest password accepted.
///
/// Length beats composition rules: a 12-character passphrase is stronger and
/// far more memorable than eight characters of forced punctuation.
pub const MIN_PASSWORD_LENGTH: usize = 12;

/// Longest password accepted.
///
/// Argon2 will happily hash megabytes; refusing early keeps a malicious
/// request from turning a login into a CPU exhaustion attack.
pub const MAX_PASSWORD_LENGTH: usize = 1024;

/// Bytes of entropy in a session token. 256 bits is not guessable.
const TOKEN_BYTES: usize = 32;

/// An Argon2id digest, safe to store.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordHashString(String);

// The point of the type is that it never appears in a log line.
impl std::fmt::Debug for PasswordHashString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PasswordHashString(<redacted>)")
    }
}

/// An empty digest, which can never verify.
///
/// Needed because [`crate::model::Account`] skips this field during
/// serialization, so deserializing one has to put *something* here. Failing
/// closed is the only acceptable default: an account reconstructed from JSON
/// cannot be signed into until its real digest is loaded from storage.
impl Default for PasswordHashString {
    fn default() -> Self {
        Self(String::new())
    }
}

impl PasswordHashString {
    /// Whether this digest could ever verify a password.
    pub fn is_usable(&self) -> bool {
        !self.0.trim().is_empty()
    }

    /// Wrap an already-computed digest, e.g. one read from the database.
    pub fn from_stored(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Reject a password that is too short, too long, or obviously guessable.
pub fn validate_password_strength(password: &str) -> Result<()> {
    let length = password.chars().count();
    if length < MIN_PASSWORD_LENGTH {
        return Err(AccountError::WeakPassword(format!(
            "password must be at least {MIN_PASSWORD_LENGTH} characters"
        )));
    }
    if password.len() > MAX_PASSWORD_LENGTH {
        return Err(AccountError::WeakPassword(
            "password is too long".to_string(),
        ));
    }
    // A handful of the most-guessed passwords. This is not a substitute for a
    // breach corpus, and it is not pretending to be one.
    const OBVIOUS: [&str; 8] = [
        "password",
        "123456789012",
        "qwertyuiop",
        "letmeinplease",
        "administrator",
        "aureonaureon",
        "111111111111",
        "passwordpassword",
    ];
    let lowered = password.to_lowercase();
    if OBVIOUS.iter().any(|entry| lowered == *entry) {
        return Err(AccountError::WeakPassword(
            "that password is too common".to_string(),
        ));
    }
    Ok(())
}

/// Hash a password for storage.
pub fn hash_password(password: &str) -> Result<PasswordHashString> {
    validate_password_strength(password)?;

    let salt = SaltString::generate(&mut OsRng);
    let digest = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|error| AccountError::Crypto(error.to_string()))?
        .to_string();

    Ok(PasswordHashString(digest))
}

/// Check a password against a stored digest.
///
/// Returns `Ok(false)` for a mismatch rather than an error, so a caller cannot
/// accidentally treat "wrong password" and "corrupt hash" the same way.
pub fn verify_password(password: &str, stored: &PasswordHashString) -> Result<bool> {
    let parsed = PasswordHash::new(&stored.0)
        .map_err(|error| AccountError::Crypto(format!("stored hash is unreadable: {error}")))?;

    match Argon2::default().verify_password(password.as_bytes(), &parsed) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::Password) => Ok(false),
        Err(error) => Err(AccountError::Crypto(error.to_string())),
    }
}

/// Spend the same work as a real verification against a throwaway hash.
///
/// Called when the named account does not exist. Without it, a missing account
/// returns in microseconds while a real one takes Argon2's full cost, and the
/// difference tells an attacker which usernames are registered.
pub fn waste_verification_time() {
    // A fixed, valid Argon2id digest of a value nobody can log in with.
    const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1\
        $c29tZXNhbHRzb21lc2FsdA$Xb7bZDW6mM1kZ7VLB5nR3F0nT3S5rQ7hE1xB1oJgKcU";
    if let Ok(parsed) = PasswordHash::new(DUMMY) {
        let _ = Argon2::default().verify_password(b"not-the-password", &parsed);
    }
}

/// A freshly minted session token.
///
/// The plaintext exists only long enough to be handed to the client; what is
/// stored is [`Self::digest`].
#[derive(Clone)]
pub struct SessionToken {
    plaintext: String,
    digest: String,
}

impl std::fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

impl SessionToken {
    /// Generate a new token from the OS random source.
    pub fn generate() -> Self {
        let mut bytes = [0u8; TOKEN_BYTES];
        // `OsRng` is the operating system's CSPRNG; a thread-local PRNG would
        // be predictable enough to matter here.
        rand::rngs::OsRng.fill_bytes(&mut bytes);

        let plaintext = hex_encode(&bytes);
        let digest = digest_token(&plaintext);
        Self { plaintext, digest }
    }

    /// The value to give the client. Never store this.
    pub fn plaintext(&self) -> &str {
        &self.plaintext
    }

    /// The value to store.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Constant-time comparison of a presented token against a stored digest.
    pub fn matches(presented: &str, stored_digest: &str) -> bool {
        let candidate = digest_token(presented);
        // Length is public; the contents must not leak through timing.
        candidate.as_bytes().ct_eq(stored_digest.as_bytes()).into()
    }
}

/// SHA-256 of a token, hex encoded.
///
/// A plain hash rather than a password KDF is right here: the input already
/// has 256 bits of entropy, so there is nothing to brute-force and no reason
/// to make every request pay Argon2's cost.
pub fn digest_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex_encode(&hasher.finalize())
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "correct horse battery";

    #[test]
    fn a_password_verifies_against_its_own_hash() {
        let hash = hash_password(GOOD).expect("should hash");
        assert!(verify_password(GOOD, &hash).unwrap());
    }

    #[test]
    fn a_wrong_password_does_not_verify() {
        let hash = hash_password(GOOD).expect("should hash");
        assert!(!verify_password("correct horse batterz", &hash).unwrap());
        assert!(!verify_password("", &hash).unwrap());
    }

    #[test]
    fn the_same_password_hashes_differently_every_time() {
        // Distinct salts: two users with the same password must not share a
        // digest, or cracking one cracks both.
        let first = hash_password(GOOD).unwrap();
        let second = hash_password(GOOD).unwrap();
        assert_ne!(first.as_str(), second.as_str());
        assert!(verify_password(GOOD, &first).unwrap());
        assert!(verify_password(GOOD, &second).unwrap());
    }

    #[test]
    fn a_hash_never_contains_the_password() {
        let hash = hash_password("mySuperSecretPhrase").unwrap();
        assert!(!hash.as_str().contains("mySuperSecretPhrase"));
    }

    #[test]
    fn debug_output_redacts_the_hash() {
        let hash = hash_password(GOOD).unwrap();
        let rendered = format!("{hash:?}");
        assert!(rendered.contains("redacted"), "{rendered}");
        assert!(!rendered.contains("argon2"), "{rendered}");
    }

    #[test]
    fn short_passwords_are_rejected() {
        let error = hash_password("short").expect_err("should reject");
        assert!(matches!(error, AccountError::WeakPassword(_)));
    }

    #[test]
    fn absurdly_long_passwords_are_rejected() {
        // Otherwise a login request can be turned into a CPU attack.
        let long = "a".repeat(MAX_PASSWORD_LENGTH + 1);
        assert!(hash_password(&long).is_err());
    }

    #[test]
    fn obvious_passwords_are_rejected() {
        for candidate in ["password", "PASSWORD", "passwordpassword"] {
            assert!(
                validate_password_strength(candidate).is_err(),
                "{candidate} should be rejected"
            );
        }
    }

    #[test]
    fn a_long_passphrase_is_accepted() {
        assert!(validate_password_strength("the quiet ferry at dawn").is_ok());
    }

    #[test]
    fn the_default_hash_can_never_verify() {
        // An account deserialized from JSON has no digest; it must fail closed.
        let empty = PasswordHashString::default();
        assert!(!empty.is_usable());
        assert!(verify_password(GOOD, &empty).is_err());
    }

    #[test]
    fn a_corrupt_stored_hash_is_an_error_not_a_silent_pass() {
        let broken = PasswordHashString::from_stored("not-a-hash");
        assert!(matches!(
            verify_password(GOOD, &broken),
            Err(AccountError::Crypto(_))
        ));
    }

    #[test]
    fn tokens_are_unique_and_long() {
        let first = SessionToken::generate();
        let second = SessionToken::generate();

        assert_ne!(first.plaintext(), second.plaintext());
        // 32 bytes, hex encoded.
        assert_eq!(first.plaintext().len(), TOKEN_BYTES * 2);
    }

    #[test]
    fn a_token_digest_is_not_the_token() {
        let token = SessionToken::generate();
        assert_ne!(token.plaintext(), token.digest());
        assert!(!token.digest().contains(token.plaintext()));
    }

    #[test]
    fn a_token_matches_its_own_digest_and_nothing_else() {
        let token = SessionToken::generate();
        assert!(SessionToken::matches(token.plaintext(), token.digest()));

        let other = SessionToken::generate();
        assert!(!SessionToken::matches(other.plaintext(), token.digest()));
        assert!(!SessionToken::matches("", token.digest()));
    }

    #[test]
    fn token_debug_output_is_redacted() {
        let token = SessionToken::generate();
        let rendered = format!("{token:?}");
        assert!(!rendered.contains(token.plaintext()), "{rendered}");
    }

    #[test]
    fn digesting_is_deterministic() {
        assert_eq!(digest_token("abc"), digest_token("abc"));
        assert_ne!(digest_token("abc"), digest_token("abd"));
    }

    #[test]
    fn the_dummy_verification_does_not_panic() {
        // It runs on every login for a missing account, so it must be robust.
        waste_verification_time();
    }
}
