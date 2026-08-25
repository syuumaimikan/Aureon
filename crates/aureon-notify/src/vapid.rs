//! VAPID: proving to a push service who is sending.
//!
//! RFC 8292. A push service will not accept an anonymous message; the sender
//! signs a short-lived ES256 JWT with a P-256 key whose public half the browser
//! was given at subscribe time. That key pair identifies the *application
//! server*, not the user, and is the same for every subscription.
//!
//! Generating a fresh key each start would invalidate every subscription ever
//! issued, so the key is configuration: generated once with
//! [`VapidKey::generate`], stored, and loaded thereafter.

use base64::Engine;
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use serde::Serialize;

use crate::error::{NotifyError, Result};

/// Base64url without padding, which is what every field in Web Push uses.
pub(crate) const B64: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// How long a signed token is valid.
///
/// Push services reject anything more than 24 hours out. Twelve leaves room
/// for clock skew in both directions without being needlessly long-lived.
const TOKEN_LIFETIME_SECONDS: i64 = 12 * 60 * 60;

/// The application server's identity.
#[derive(Clone)]
pub struct VapidKey {
    signing: SigningKey,
    /// Uncompressed SEC1 public point, base64url. This is what a browser is
    /// given as `applicationServerKey`.
    public_b64: String,
    /// Contact for the push service operator, `mailto:` or `https:`.
    subject: String,
}

impl std::fmt::Debug for VapidKey {
    /// Redacting: the private half must not reach a log.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VapidKey")
            .field("public_b64", &self.public_b64)
            .field("subject", &self.subject)
            .field("private", &"<redacted>")
            .finish()
    }
}

#[derive(Serialize)]
struct JwtHeader {
    typ: &'static str,
    alg: &'static str,
}

#[derive(Serialize)]
struct JwtClaims<'a> {
    /// Origin of the push endpoint, e.g. `https://fcm.googleapis.com`.
    aud: &'a str,
    /// Expiry, seconds since the epoch.
    exp: i64,
    /// Who to contact about this sender.
    sub: &'a str,
}

impl VapidKey {
    /// A new application-server key pair.
    ///
    /// Run once. Persist the private half; regenerating invalidates every
    /// subscription a browser has ever accepted from this server.
    pub fn generate(subject: impl Into<String>) -> Self {
        let signing = SigningKey::random(&mut rand::thread_rng());
        Self::from_signing_key(signing, subject)
    }

    /// Load from a stored base64url private scalar.
    pub fn from_private_b64(private: &str, subject: impl Into<String>) -> Result<Self> {
        let bytes = B64
            .decode(private.trim())
            .map_err(|_| NotifyError::Config("VAPID private key is not base64url".to_string()))?;
        let signing = SigningKey::from_slice(&bytes).map_err(|_| {
            NotifyError::Config("VAPID private key is not a P-256 scalar".to_string())
        })?;
        Ok(Self::from_signing_key(signing, subject))
    }

    fn from_signing_key(signing: SigningKey, subject: impl Into<String>) -> Self {
        let public_b64 = B64.encode(
            signing
                .verifying_key()
                .as_affine()
                .to_encoded_point(false)
                .as_bytes(),
        );
        Self {
            signing,
            public_b64,
            subject: subject.into(),
        }
    }

    /// The private scalar, base64url. For writing to configuration once.
    pub fn private_b64(&self) -> String {
        B64.encode(self.signing.to_bytes())
    }

    /// The public key a browser needs as `applicationServerKey`.
    pub fn public_b64(&self) -> &str {
        &self.public_b64
    }

    /// The `Authorization` header value for one push endpoint.
    ///
    /// The audience is the endpoint's origin, not the whole URL: a token
    /// scoped to a full endpoint would be rejected, and one with no audience
    /// would be usable against any service.
    pub fn authorization_header(
        &self,
        endpoint: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<String> {
        let audience = origin_of(endpoint)?;

        let header = serde_json::to_vec(&JwtHeader {
            typ: "JWT",
            alg: "ES256",
        })
        .map_err(|error| NotifyError::Config(error.to_string()))?;

        let claims = serde_json::to_vec(&JwtClaims {
            aud: &audience,
            exp: now.timestamp() + TOKEN_LIFETIME_SECONDS,
            sub: &self.subject,
        })
        .map_err(|error| NotifyError::Config(error.to_string()))?;

        let signing_input = format!("{}.{}", B64.encode(header), B64.encode(claims));
        let signature: Signature = self.signing.sign(signing_input.as_bytes());
        // ES256 is the raw r||s pair, not the ASN.1 wrapping `to_der` produces.
        let token = format!("{signing_input}.{}", B64.encode(signature.to_bytes()));

        Ok(format!("vapid t={token}, k={}", self.public_b64))
    }
}

/// `https://host[:port]` from a full endpoint URL.
fn origin_of(endpoint: &str) -> Result<String> {
    let (scheme, rest) = endpoint
        .split_once("://")
        .ok_or_else(|| NotifyError::Config(format!("push endpoint has no scheme: {endpoint}")))?;
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() {
        return Err(NotifyError::Config(format!(
            "push endpoint has no host: {endpoint}"
        )));
    }
    Ok(format!("{scheme}://{host}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generated_key_round_trips_through_its_stored_form() {
        // The private half is written to configuration and read back on every
        // start. If that trip lost anything, every existing subscription would
        // stop working after a restart.
        let key = VapidKey::generate("mailto:ops@example.com");
        let restored =
            VapidKey::from_private_b64(&key.private_b64(), "mailto:ops@example.com").unwrap();
        assert_eq!(restored.public_b64(), key.public_b64());
    }

    #[test]
    fn the_public_key_is_an_uncompressed_p256_point() {
        // A browser rejects anything else as `applicationServerKey`.
        let key = VapidKey::generate("mailto:ops@example.com");
        let bytes = B64.decode(key.public_b64()).unwrap();
        assert_eq!(bytes.len(), 65, "uncompressed SEC1 is 65 bytes");
        assert_eq!(bytes[0], 0x04, "uncompressed points start with 0x04");
    }

    #[test]
    fn the_audience_is_the_origin_not_the_whole_endpoint() {
        // A token scoped to the full endpoint is rejected; one with no
        // audience would be replayable against any push service.
        assert_eq!(
            origin_of("https://fcm.googleapis.com/fcm/send/abc123").unwrap(),
            "https://fcm.googleapis.com"
        );
        assert_eq!(
            origin_of("https://updates.push.services.mozilla.com/wpush/v2/xyz").unwrap(),
            "https://updates.push.services.mozilla.com"
        );
    }

    #[test]
    fn a_port_stays_part_of_the_origin() {
        assert_eq!(
            origin_of("https://push.example.com:8443/send/x").unwrap(),
            "https://push.example.com:8443"
        );
    }

    #[test]
    fn a_malformed_endpoint_is_refused() {
        assert!(origin_of("not-a-url").is_err());
        assert!(origin_of("https:///no-host").is_err());
    }

    #[test]
    fn the_header_carries_a_three_part_token_and_the_public_key() {
        let key = VapidKey::generate("mailto:ops@example.com");
        let header = key
            .authorization_header(
                "https://fcm.googleapis.com/fcm/send/abc",
                chrono::Utc::now(),
            )
            .unwrap();

        assert!(header.starts_with("vapid t="));
        let token = header
            .trim_start_matches("vapid t=")
            .split(',')
            .next()
            .unwrap();
        assert_eq!(token.split('.').count(), 3, "a JWT has three parts");
        assert!(header.contains(&format!("k={}", key.public_b64())));
    }

    #[test]
    fn the_signature_is_raw_r_s_rather_than_der() {
        // A DER-wrapped signature is a valid ECDSA signature and an invalid
        // ES256 JWT; push services reject it, and the failure looks like a
        // key problem rather than an encoding one.
        let key = VapidKey::generate("mailto:ops@example.com");
        let header = key
            .authorization_header(
                "https://fcm.googleapis.com/fcm/send/abc",
                chrono::Utc::now(),
            )
            .unwrap();
        let token = header
            .trim_start_matches("vapid t=")
            .split(',')
            .next()
            .unwrap();
        let signature = B64.decode(token.split('.').nth(2).unwrap()).unwrap();
        assert_eq!(signature.len(), 64, "ES256 is a 64-byte r||s pair");
    }

    #[test]
    fn the_token_verifies_against_the_advertised_public_key() {
        use p256::ecdsa::signature::Verifier;

        let key = VapidKey::generate("mailto:ops@example.com");
        let now = chrono::Utc::now();
        let header = key
            .authorization_header("https://fcm.googleapis.com/fcm/send/abc", now)
            .unwrap();

        let token = header
            .trim_start_matches("vapid t=")
            .split(',')
            .next()
            .unwrap();
        let parts: Vec<&str> = token.split('.').collect();
        let signing_input = format!("{}.{}", parts[0], parts[1]);
        let signature = Signature::from_slice(&B64.decode(parts[2]).unwrap()).unwrap();

        // Recover the verifying key from the `k=` parameter, exactly as a push
        // service would, rather than from the struct.
        let advertised = B64.decode(key.public_b64()).unwrap();
        let verifying =
            p256::ecdsa::VerifyingKey::from_sec1_bytes(&advertised).expect("valid public key");

        verifying
            .verify(signing_input.as_bytes(), &signature)
            .expect("a push service must be able to verify this token");
    }

    #[test]
    fn the_claims_name_the_audience_and_an_expiry_in_the_future() {
        let key = VapidKey::generate("mailto:ops@example.com");
        let now = chrono::Utc::now();
        let header = key
            .authorization_header("https://fcm.googleapis.com/fcm/send/abc", now)
            .unwrap();
        let token = header
            .trim_start_matches("vapid t=")
            .split(',')
            .next()
            .unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&B64.decode(token.split('.').nth(1).unwrap()).unwrap()).unwrap();

        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["sub"], "mailto:ops@example.com");
        let exp = claims["exp"].as_i64().unwrap();
        assert!(exp > now.timestamp());
        // Push services reject tokens valid for more than a day.
        assert!(exp - now.timestamp() <= 24 * 60 * 60);
    }

    #[test]
    fn the_private_key_never_appears_in_debug_output() {
        // These land in logs; a leaked application-server key lets anyone send
        // notifications that look like they came from this deployment.
        let key = VapidKey::generate("mailto:ops@example.com");
        let rendered = format!("{key:?}");
        assert!(rendered.contains("<redacted>"));
        assert!(!rendered.contains(&key.private_b64()));
    }

    #[test]
    fn a_stored_key_that_is_not_a_key_is_an_error_not_a_panic() {
        assert!(VapidKey::from_private_b64("not base64!!", "mailto:a@b.c").is_err());
        assert!(VapidKey::from_private_b64(&B64.encode([0u8; 8]), "mailto:a@b.c").is_err());
    }
}
