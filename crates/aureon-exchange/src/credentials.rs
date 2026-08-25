//! Storing exchange API keys.
//!
//! This is the most dangerous data the platform holds. A read-only exchange
//! key still exposes an entire trading history, every balance, and often the
//! account's identity — and a key with withdrawal permission can empty it.
//!
//! Four rules follow, and each is enforced rather than documented:
//!
//! 1. **Encrypted at rest.** AES-256-GCM under a key from configuration, so a
//!    database dump on its own yields nothing.
//! 2. **Never rendered.** [`Credentials`] has a hand-written `Debug` that
//!    prints a masked prefix. There is no code path that formats the secret.
//! 3. **Never returned.** The API hands back [`CredentialSummary`], which
//!    cannot carry the secret because it has no field for it.
//! 4. **Read-only is asked for and checked where an exchange will say.** A key
//!    with withdrawal permission is refused, because nothing here needs it and
//!    holding one is a liability with no upside.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{ExchangeError, Result};

const B64: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::STANDARD;

/// One exchange's API credentials.
///
/// Constructed from what a user pastes in, and destroyed by the type system
/// everywhere else: nothing derives `Debug`, `Serialize` or `Display` in a way
/// that would let the secret escape.
#[derive(Clone, PartialEq)]
pub struct Credentials {
    pub key: String,
    pub secret: String,
    /// A third value some exchanges require — OKX calls it a passphrase.
    pub passphrase: Option<String>,
}

impl std::fmt::Debug for Credentials {
    /// Masked. These land in logs and error reports, and a leaked key here is
    /// a leaked trading history.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("key", &mask(&self.key))
            .field("secret", &"<redacted>")
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl Credentials {
    pub fn new(key: &str, secret: &str, passphrase: Option<&str>) -> Result<Self> {
        let key = key.trim().to_string();
        let secret = secret.trim().to_string();

        if key.is_empty() || secret.is_empty() {
            return Err(ExchangeError::Credentials(
                "both an API key and a secret are required".to_string(),
            ));
        }
        // Every exchange's keys are longer than this. A short one is a paste
        // that lost characters, and finding out at signing time gives an
        // authentication error rather than the real cause.
        if key.len() < 16 || secret.len() < 16 {
            return Err(ExchangeError::Credentials(
                "that key or secret looks truncated — check the whole value was pasted".to_string(),
            ));
        }

        Ok(Self {
            key,
            secret,
            passphrase: passphrase
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
        })
    }

    /// The first characters of the key, for showing which credential this is.
    pub fn masked(&self) -> String {
        mask(&self.key)
    }

    /// A stable identifier for the key, without storing the key to compare.
    ///
    /// Lets "you already added this key" be answered without a second copy of
    /// the secret sitting anywhere.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.key.as_bytes());
        format!("{:x}", digest)[..16].to_string()
    }
}

/// Enough to identify a stored credential, and nothing more.
///
/// Deliberately has no secret field: an endpoint returning this cannot leak
/// one by forgetting to strip it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CredentialSummary {
    pub exchange: String,
    /// User's own name for it, e.g. "Binance (main)".
    pub label: String,
    /// First characters of the API key.
    pub key_preview: String,
    pub fingerprint: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<chrono::DateTime<chrono::Utc>>,
    /// What the exchange said this key can do, when it will say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<String>,
}

fn mask(value: &str) -> String {
    let visible: String = value.chars().take(6).collect();
    format!("{visible}…")
}

/// The key credentials are encrypted under.
///
/// Derived from a configured secret rather than used raw, so a short or
/// low-entropy setting still produces a full-length key — and so the same
/// setting always produces the same key, which is what lets a restart read
/// what the previous process wrote.
#[derive(Clone)]
pub struct Vault {
    cipher: Aes256Gcm,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Vault(<key redacted>)")
    }
}

impl Vault {
    /// Build from a configured secret.
    ///
    /// Rejects a short one rather than stretching it: this protects exchange
    /// keys, and a four-character passphrase would make the encryption
    /// decorative.
    pub fn from_secret(secret: &str) -> Result<Self> {
        let secret = secret.trim();
        if secret.len() < 32 {
            return Err(ExchangeError::Credentials(
                "AUREON_VAULT_KEY must be at least 32 characters — it protects exchange API \
                 keys, and a short one makes the encryption decorative"
                    .to_string(),
            ));
        }

        // A plain SHA-256 of the configured value. Not a password hash,
        // because this is a machine-generated secret from configuration
        // rather than something a person chose, so there is nothing to slow
        // an attacker's guessing of.
        let key = Sha256::digest(secret.as_bytes());
        Ok(Self {
            cipher: Aes256Gcm::new_from_slice(&key)
                .map_err(|error| ExchangeError::Crypto(error.to_string()))?,
        })
    }

    /// Encrypt, returning `nonce:ciphertext` in base64.
    ///
    /// A fresh nonce per call, prefixed rather than stored separately: a nonce
    /// reused across two secrets under one key breaks AES-GCM outright, and
    /// keeping it beside the ciphertext removes any chance of the two being
    /// paired up wrongly later.
    pub fn seal(&self, plaintext: &str) -> Result<String> {
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);

        let ciphertext = self
            .cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_bytes())
            .map_err(|error| ExchangeError::Crypto(error.to_string()))?;

        Ok(format!(
            "{}:{}",
            B64.encode(nonce_bytes),
            B64.encode(ciphertext)
        ))
    }

    /// Decrypt what [`Self::seal`] produced.
    pub fn open(&self, sealed: &str) -> Result<String> {
        let (nonce, ciphertext) = sealed.split_once(':').ok_or_else(|| {
            ExchangeError::Crypto("stored credential is not in nonce:ciphertext form".to_string())
        })?;

        let nonce = B64
            .decode(nonce)
            .map_err(|_| ExchangeError::Crypto("stored nonce is not base64".to_string()))?;
        let ciphertext = B64
            .decode(ciphertext)
            .map_err(|_| ExchangeError::Crypto("stored ciphertext is not base64".to_string()))?;

        if nonce.len() != 12 {
            return Err(ExchangeError::Crypto(
                "stored nonce is the wrong length".to_string(),
            ));
        }

        let plaintext = self
            .cipher
            .decrypt(Nonce::from_slice(&nonce), ciphertext.as_ref())
            .map_err(|_| {
                // Authentication failure means the wrong key or a tampered
                // record. Both need a human, and neither is worth guessing at.
                ExchangeError::Crypto(
                    "could not decrypt a stored credential — AUREON_VAULT_KEY has changed, or \
                     the record was altered"
                        .to_string(),
                )
            })?;

        String::from_utf8(plaintext)
            .map_err(|_| ExchangeError::Crypto("decrypted credential is not text".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> Vault {
        Vault::from_secret("a-configured-secret-of-at-least-32-chars").unwrap()
    }

    #[test]
    fn a_secret_round_trips() {
        let sealed = vault().seal("my-api-secret").unwrap();
        assert_eq!(vault().open(&sealed).unwrap(), "my-api-secret");
    }

    #[test]
    fn the_stored_form_does_not_contain_the_secret() {
        // The point of the exercise. A database dump must yield nothing.
        let sealed = vault().seal("my-api-secret").unwrap();
        assert!(!sealed.contains("my-api-secret"));
    }

    #[test]
    fn two_seals_of_one_secret_differ() {
        // A reused nonce under one key breaks AES-GCM outright, so a fresh
        // one per call is not an optimisation.
        let vault = vault();
        assert_ne!(vault.seal("same").unwrap(), vault.seal("same").unwrap());
    }

    #[test]
    fn the_wrong_key_cannot_open_it_and_says_why() {
        let sealed = vault().seal("my-api-secret").unwrap();
        let other = Vault::from_secret("a-different-secret-of-at-least-32-chars!").unwrap();

        let error = other.open(&sealed).unwrap_err();
        // Naming the setting is the difference between a fixable problem and
        // a mystery after a redeploy.
        assert!(error.to_string().contains("AUREON_VAULT_KEY"), "{error}");
    }

    #[test]
    fn a_tampered_record_is_rejected_rather_than_returning_garbage() {
        // AES-GCM authenticates; without that check a flipped bit would come
        // back as a corrupt secret and fail at the exchange instead.
        let sealed = vault().seal("my-api-secret").unwrap();
        let (nonce, ciphertext) = sealed.split_once(':').unwrap();

        let mut bytes = B64.decode(ciphertext).unwrap();
        bytes[0] ^= 0x01;
        let tampered = format!("{nonce}:{}", B64.encode(&bytes));

        assert!(vault().open(&tampered).is_err());
    }

    #[test]
    fn a_malformed_stored_value_is_an_error_not_a_panic() {
        for bad in ["", "no-colon", "not base64:also not base64", ":"] {
            assert!(vault().open(bad).is_err(), "'{bad}' should be refused");
        }
    }

    #[test]
    fn a_short_vault_key_is_refused_rather_than_stretched() {
        // Stretching would make a four-character passphrase look like real
        // protection for a key that can read someone's whole trading history.
        let error = Vault::from_secret("short").unwrap_err();
        assert!(error.to_string().contains("32 characters"), "{error}");
    }

    #[test]
    fn the_same_configured_secret_always_gives_the_same_key() {
        // Otherwise a restart could not read what the previous process wrote.
        let sealed = Vault::from_secret("a-configured-secret-of-at-least-32-chars")
            .unwrap()
            .seal("value")
            .unwrap();
        let reopened = Vault::from_secret("a-configured-secret-of-at-least-32-chars")
            .unwrap()
            .open(&sealed)
            .unwrap();
        assert_eq!(reopened, "value");
    }

    #[test]
    fn credentials_never_render_their_secret() {
        // These land in logs and error reports.
        let credentials = Credentials::new(
            "AKIAIOSFODNN7EXAMPLE1234",
            "wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY",
            None,
        )
        .unwrap();

        let rendered = format!("{credentials:?}");
        assert!(!rendered.contains("wJalrXUtnFEMI"), "{rendered}");
        assert!(rendered.contains("<redacted>"));
        // The key is masked rather than hidden, so a user can tell which
        // credential a message is about.
        assert!(rendered.contains("AKIAIO"));
    }

    #[test]
    fn a_passphrase_is_redacted_but_its_presence_is_visible() {
        let credentials = Credentials::new(
            "AKIAIOSFODNN7EXAMPLE1234",
            "wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY",
            Some("a-passphrase"),
        )
        .unwrap();
        let rendered = format!("{credentials:?}");
        assert!(!rendered.contains("a-passphrase"));
        assert!(rendered.contains("Some(\"<redacted>\")"), "{rendered}");
    }

    #[test]
    fn the_vault_itself_does_not_print_its_key() {
        assert_eq!(format!("{:?}", vault()), "Vault(<key redacted>)");
    }

    #[test]
    fn a_truncated_paste_is_caught_at_entry_rather_than_at_signing() {
        // Otherwise the user sees "authentication failed" and looks at the
        // wrong thing.
        let error = Credentials::new("short", "alsoshort", None).unwrap_err();
        assert!(error.to_string().contains("truncated"), "{error}");
    }

    #[test]
    fn an_empty_credential_is_refused() {
        assert!(Credentials::new("", "", None).is_err());
        assert!(Credentials::new("AKIAIOSFODNN7EXAMPLE1234", "  ", None).is_err());
    }

    #[test]
    fn a_fingerprint_identifies_a_key_without_storing_it() {
        // Lets "you already added this key" be answered without a second copy
        // of the secret sitting anywhere.
        let first = Credentials::new(
            "AKIAIOSFODNN7EXAMPLE1234",
            "wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY",
            None,
        )
        .unwrap();
        let same_key = Credentials::new(
            "AKIAIOSFODNN7EXAMPLE1234",
            "a-completely-different-secret-value",
            None,
        )
        .unwrap();
        let other = Credentials::new(
            "BKIAIOSFODNN7EXAMPLE1234",
            "wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY",
            None,
        )
        .unwrap();

        assert_eq!(first.fingerprint(), same_key.fingerprint());
        assert_ne!(first.fingerprint(), other.fingerprint());
        assert!(!first.fingerprint().contains("AKIAIO"));
    }

    #[test]
    fn a_summary_has_nowhere_to_put_a_secret() {
        // The type is the guarantee: an endpoint returning this cannot leak
        // one by forgetting to strip it.
        let summary = CredentialSummary {
            exchange: "binance".to_string(),
            label: "main".to_string(),
            key_preview: "AKIAIO…".to_string(),
            fingerprint: "abc123".to_string(),
            created_at: chrono::Utc::now(),
            last_synced_at: None,
            permissions: Some("read".to_string()),
        };

        let json = serde_json::to_string(&summary).unwrap();
        assert!(!json.contains("secret"), "{json}");
    }
}
