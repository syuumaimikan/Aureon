//! Encrypting a push message for one subscription.
//!
//! RFC 8291, `aes128gcm`. The push service is an untrusted relay: it stores and
//! forwards the message but must not be able to read it. So the payload is
//! encrypted to a key only the subscribing browser holds, and the service sees
//! an opaque blob.
//!
//! The shape of it:
//!
//! 1. The browser gave us `p256dh` (its public key) and `auth` (a 16-byte
//!    secret) at subscribe time.
//! 2. We make an ephemeral P-256 key pair and do ECDH with `p256dh`.
//! 3. That shared secret plus `auth` derives, via HKDF, the content-encryption
//!    key and nonce.
//! 4. The payload is padded, sealed with AES-128-GCM, and prefixed with a
//!    header carrying the salt and our ephemeral public key so the browser can
//!    repeat the derivation.
//!
//! Written out here rather than taken from a crate because every Web Push
//! crate brings its own HTTP stack, and this is the only part that is not
//! already available.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine;
use hkdf::Hkdf;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use rand::RngCore;
use sha2::Sha256;

use crate::error::{NotifyError, Result};
use crate::vapid::B64;

/// The record size we advertise. Larger than any payload we send, so there is
/// exactly one record and no chunking to get wrong.
const RECORD_SIZE: u32 = 4096;

/// The most plaintext one record can carry: the record size less the 16-byte
/// GCM tag and the single-byte padding delimiter.
pub const MAX_PAYLOAD: usize = RECORD_SIZE as usize - 16 - 1;

/// A browser's subscription keys, as `PushSubscription.getKey()` returns them.
#[derive(Debug, Clone)]
pub struct SubscriptionKeys {
    /// The browser's public key, base64url, uncompressed SEC1.
    pub p256dh: String,
    /// A 16-byte shared secret, base64url.
    pub auth: String,
}

/// Encrypt `payload` for a subscription.
///
/// `salt` and `ephemeral` are parameters rather than generated inside, which
/// makes this a pure function and therefore testable: with both pinned, the
/// output can be compared byte for byte. Production callers use [`encrypt`],
/// which supplies fresh randomness for both.
///
/// `ephemeral` is a `SecretKey` rather than p256's `EphemeralSecret` because
/// the latter cannot be constructed from a fixed value, and an untestable
/// derivation is the worse risk here. It is still ephemeral in use: [`encrypt`]
/// generates one per message and drops it immediately.
pub fn encrypt_with(
    keys: &SubscriptionKeys,
    payload: &[u8],
    salt: [u8; 16],
    ephemeral: &SecretKey,
) -> Result<Vec<u8>> {
    if payload.len() > MAX_PAYLOAD {
        return Err(NotifyError::PayloadTooLarge {
            len: payload.len(),
            max: MAX_PAYLOAD,
        });
    }

    let client_public_bytes = B64
        .decode(keys.p256dh.trim())
        .map_err(|_| NotifyError::Subscription("p256dh is not base64url".to_string()))?;
    let client_public = PublicKey::from_sec1_bytes(&client_public_bytes)
        .map_err(|_| NotifyError::Subscription("p256dh is not a P-256 point".to_string()))?;

    let auth = B64
        .decode(keys.auth.trim())
        .map_err(|_| NotifyError::Subscription("auth is not base64url".to_string()))?;
    if auth.len() != 16 {
        return Err(NotifyError::Subscription(format!(
            "auth secret must be 16 bytes, got {}",
            auth.len()
        )));
    }

    let server_public = ephemeral.public_key();
    let server_public_bytes = server_public.as_affine().to_encoded_point(false);
    let server_public_bytes = server_public_bytes.as_bytes();

    let shared =
        p256::ecdh::diffie_hellman(ephemeral.to_nonzero_scalar(), client_public.as_affine());

    // The key-derivation "info" binds the derived key to both parties' public
    // keys, so a secret from one subscription cannot decrypt another's message.
    let mut key_info = Vec::with_capacity(14 + 1 + 2 + 65 + 2 + 65);
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(&client_public_bytes);
    key_info.extend_from_slice(server_public_bytes);

    let (prk, _) = Hkdf::<Sha256>::extract(Some(&auth), shared.raw_secret_bytes());
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::from_prk(&prk)
        .map_err(|error| NotifyError::Crypto(error.to_string()))?
        .expand(&key_info, &mut ikm)
        .map_err(|error| NotifyError::Crypto(error.to_string()))?;

    let hkdf = Hkdf::<Sha256>::new(Some(&salt), &ikm);

    let mut content_key = [0u8; 16];
    hkdf.expand(b"Content-Encoding: aes128gcm\0", &mut content_key)
        .map_err(|error| NotifyError::Crypto(error.to_string()))?;

    let mut nonce = [0u8; 12];
    hkdf.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|error| NotifyError::Crypto(error.to_string()))?;

    // A single record, so the padding delimiter is 0x02 ("last record").
    let mut plaintext = payload.to_vec();
    plaintext.push(0x02);

    let cipher = Aes128Gcm::new_from_slice(&content_key)
        .map_err(|error| NotifyError::Crypto(error.to_string()))?;
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &plaintext,
                aad: b"",
            },
        )
        .map_err(|error| NotifyError::Crypto(error.to_string()))?;

    // aes128gcm header: salt(16) ‖ rs(4, big endian) ‖ idlen(1) ‖ keyid.
    let mut body = Vec::with_capacity(21 + server_public_bytes.len() + ciphertext.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(server_public_bytes.len() as u8);
    body.extend_from_slice(server_public_bytes);
    body.extend_from_slice(&ciphertext);

    Ok(body)
}

/// Encrypt `payload` for a subscription with a fresh salt and ephemeral key.
pub fn encrypt(keys: &SubscriptionKeys, payload: &[u8]) -> Result<Vec<u8>> {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    encrypt_with(
        keys,
        payload,
        salt,
        &SecretKey::random(&mut rand::thread_rng()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hkdf::Hkdf;
    use p256::SecretKey;

    /// Derive the same keys a browser would, given its private key.
    ///
    /// This is the receiving half of RFC 8291, written only for the tests: it
    /// is what proves the sending half produces something decryptable rather
    /// than merely something well-formed.
    fn decrypt(body: &[u8], client_secret: &SecretKey, auth: &[u8]) -> Vec<u8> {
        let salt = &body[0..16];
        let idlen = body[20] as usize;
        let server_public_bytes = &body[21..21 + idlen];
        let ciphertext = &body[21 + idlen..];

        let server_public = PublicKey::from_sec1_bytes(server_public_bytes).unwrap();
        let shared = p256::ecdh::diffie_hellman(
            client_secret.to_nonzero_scalar(),
            server_public.as_affine(),
        );

        let client_public_bytes = client_secret
            .public_key()
            .as_affine()
            .to_encoded_point(false);

        let mut key_info = Vec::new();
        key_info.extend_from_slice(b"WebPush: info\0");
        key_info.extend_from_slice(client_public_bytes.as_bytes());
        key_info.extend_from_slice(server_public_bytes);

        let (prk, _) = Hkdf::<Sha256>::extract(Some(auth), shared.raw_secret_bytes());
        let mut ikm = [0u8; 32];
        Hkdf::<Sha256>::from_prk(&prk)
            .unwrap()
            .expand(&key_info, &mut ikm)
            .unwrap();

        let hkdf = Hkdf::<Sha256>::new(Some(salt), &ikm);
        let mut content_key = [0u8; 16];
        hkdf.expand(b"Content-Encoding: aes128gcm\0", &mut content_key)
            .unwrap();
        let mut nonce = [0u8; 12];
        hkdf.expand(b"Content-Encoding: nonce\0", &mut nonce)
            .unwrap();

        let cipher = Aes128Gcm::new_from_slice(&content_key).unwrap();
        let mut plaintext = cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: ciphertext,
                    aad: b"",
                },
            )
            .expect("the browser must be able to decrypt this");

        // Strip the padding delimiter.
        assert_eq!(plaintext.pop(), Some(0x02));
        plaintext
    }

    fn subscription() -> (SubscriptionKeys, SecretKey, Vec<u8>) {
        let secret = SecretKey::random(&mut rand::thread_rng());
        let mut auth = vec![0u8; 16];
        rand::thread_rng().fill_bytes(&mut auth);
        let keys = SubscriptionKeys {
            p256dh: B64.encode(
                secret
                    .public_key()
                    .as_affine()
                    .to_encoded_point(false)
                    .as_bytes(),
            ),
            auth: B64.encode(&auth),
        };
        (keys, secret, auth)
    }

    #[test]
    fn what_we_encrypt_is_what_the_browser_decrypts() {
        // The whole point. A well-formed body that does not decrypt would
        // produce a 201 from the push service and silence on the device.
        let (keys, secret, auth) = subscription();
        let message = br#"{"title":"AAPL moved 6%","body":"in the last hour"}"#;

        let body = encrypt(&keys, message).unwrap();
        assert_eq!(decrypt(&body, &secret, &auth), message.to_vec());
    }

    #[test]
    fn the_header_has_the_shape_rfc_8188_requires() {
        let (keys, _, _) = subscription();
        let body = encrypt(&keys, b"hello").unwrap();

        assert!(body.len() > 21);
        let record_size = u32::from_be_bytes(body[16..20].try_into().unwrap());
        assert_eq!(record_size, RECORD_SIZE);
        assert_eq!(body[20], 65, "the key id is an uncompressed P-256 point");
        assert_eq!(body[21], 0x04, "uncompressed points start with 0x04");
    }

    #[test]
    fn two_messages_to_one_subscription_never_reuse_a_salt() {
        // Reusing a salt with a derived nonce would repeat the GCM nonce,
        // which is the one thing that breaks AES-GCM outright.
        let (keys, _, _) = subscription();
        let first = encrypt(&keys, b"same message").unwrap();
        let second = encrypt(&keys, b"same message").unwrap();

        assert_ne!(&first[0..16], &second[0..16], "salts must differ");
        assert_ne!(first, second);
    }

    #[test]
    fn a_message_encrypted_for_one_subscription_does_not_open_with_anothers_keys() {
        let (keys, _, _) = subscription();
        let (_, other_secret, other_auth) = subscription();

        let body = encrypt(&keys, b"private").unwrap();
        // The derivation binds both public keys and the auth secret, so this
        // must fail rather than produce garbage.
        let result = std::panic::catch_unwind(|| decrypt(&body, &other_secret, &other_auth));
        assert!(result.is_err());
    }

    #[test]
    fn an_empty_payload_still_round_trips() {
        let (keys, secret, auth) = subscription();
        let body = encrypt(&keys, b"").unwrap();
        assert_eq!(decrypt(&body, &secret, &auth), Vec::<u8>::new());
    }

    #[test]
    fn the_largest_allowed_payload_round_trips() {
        let (keys, secret, auth) = subscription();
        let message = vec![b'x'; MAX_PAYLOAD];
        let body = encrypt(&keys, &message).unwrap();
        assert_eq!(decrypt(&body, &secret, &auth), message);
    }

    #[test]
    fn an_oversized_payload_is_refused_before_it_is_sent() {
        // One byte past the record means silent truncation or a rejected
        // request; refusing here makes the cause obvious.
        let (keys, _, _) = subscription();
        let error = encrypt(&keys, &vec![b'x'; MAX_PAYLOAD + 1]).unwrap_err();
        assert!(matches!(error, NotifyError::PayloadTooLarge { .. }));
    }

    #[test]
    fn a_malformed_subscription_is_an_error_not_a_panic() {
        // These arrive from a client and are stored; a bad one must not take
        // down the send loop for every other subscriber.
        let bad_key = SubscriptionKeys {
            p256dh: "not base64!!".to_string(),
            auth: B64.encode([0u8; 16]),
        };
        assert!(encrypt(&bad_key, b"x").is_err());

        let (mut keys, _, _) = subscription();
        keys.p256dh = B64.encode([0u8; 10]);
        assert!(encrypt(&keys, b"x").is_err());
    }

    #[test]
    fn an_auth_secret_of_the_wrong_length_is_refused() {
        // 16 bytes is required by RFC 8291; a shorter one would derive a key
        // both sides compute differently, which fails silently on the device.
        let (mut keys, _, _) = subscription();
        keys.auth = B64.encode([0u8; 8]);
        let error = encrypt(&keys, b"x").unwrap_err();
        assert!(error.to_string().contains("16 bytes"), "{error}");
    }

    #[test]
    fn a_fixed_salt_and_key_give_a_reproducible_body() {
        // With both random inputs pinned, encryption is a pure function.
        // Without this, a change to the derivation could only be caught by a
        // live device -- and would look like a delivery problem.
        let (keys, secret, auth) = subscription();
        let ephemeral = SecretKey::random(&mut rand::thread_rng());
        let salt = [7u8; 16];

        let first = encrypt_with(&keys, b"stable", salt, &ephemeral).unwrap();
        let second = encrypt_with(&keys, b"stable", salt, &ephemeral).unwrap();

        assert_eq!(first, second);
        assert_eq!(decrypt(&first, &secret, &auth), b"stable".to_vec());
    }

    #[test]
    fn a_different_salt_changes_every_byte_after_the_header() {
        // The salt feeds the key and nonce derivation, so it is what stops two
        // identical messages from producing the same ciphertext.
        let (keys, _, _) = subscription();
        let ephemeral = SecretKey::random(&mut rand::thread_rng());

        let first = encrypt_with(&keys, b"stable", [1u8; 16], &ephemeral).unwrap();
        let second = encrypt_with(&keys, b"stable", [2u8; 16], &ephemeral).unwrap();

        assert_ne!(first[86..], second[86..], "ciphertexts must differ");
    }
}
