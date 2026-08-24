//! Sessions.
//!
//! Opaque server-side tokens rather than JWTs, for one reason that matters in
//! a trading application: a JWT cannot be revoked before it expires. Signing
//! out on a lost phone has to take effect immediately, and it only can if the
//! server holds the list.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// How long a session lasts without being used.
pub const DEFAULT_SESSION_DAYS: i64 = 30;

/// A signed-in device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub account_id: Uuid,
    /// SHA-256 of the token. The token itself is never stored.
    #[serde(skip_serializing)]
    pub token_digest: String,
    /// What the user should recognise this session as, e.g. "Pixel 8".
    pub device_label: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl Session {
    pub fn new(
        account_id: Uuid,
        token_digest: String,
        device_label: &str,
        lifetime_days: i64,
    ) -> Self {
        let now = Utc::now();
        let label = device_label.trim();
        Self {
            id: Uuid::new_v4(),
            account_id,
            token_digest,
            device_label: if label.is_empty() {
                "Unknown device".to_string()
            } else {
                // Bounded: this is user-controlled text that ends up in a list.
                label.chars().take(80).collect()
            },
            created_at: now,
            last_seen_at: now,
            expires_at: now + Duration::days(lifetime_days.clamp(1, 365)),
        }
    }

    pub fn is_expired(&self, at: DateTime<Utc>) -> bool {
        at >= self.expires_at
    }

    /// Record use and slide the expiry forward.
    ///
    /// Sliding rather than fixed expiry means an app someone opens daily never
    /// signs itself out, while one abandoned for a month does.
    pub fn touch(&mut self, at: DateTime<Utc>, lifetime_days: i64) {
        self.last_seen_at = at;
        self.expires_at = at + Duration::days(lifetime_days.clamp(1, 365));
    }
}

/// A session as shown to the user in a device list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: Uuid,
    pub device_label: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// True for the session making the request.
    pub current: bool,
}

impl Session {
    pub fn summary(&self, current: bool) -> SessionSummary {
        SessionSummary {
            id: self.id,
            device_label: self.device_label.clone(),
            created_at: self.created_at,
            last_seen_at: self.last_seen_at,
            expires_at: self.expires_at,
            current,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session::new(Uuid::new_v4(), "digest".to_string(), "Pixel 8", 30)
    }

    #[test]
    fn a_new_session_is_live() {
        let session = session();
        assert!(!session.is_expired(Utc::now()));
        assert!(session.expires_at > Utc::now());
    }

    #[test]
    fn a_session_expires_after_its_lifetime() {
        let session = session();
        assert!(session.is_expired(Utc::now() + Duration::days(31)));
    }

    #[test]
    fn touching_slides_the_expiry_forward() {
        let mut session = session();
        let original = session.expires_at;

        let later = Utc::now() + Duration::days(10);
        session.touch(later, 30);

        assert!(session.expires_at > original);
        assert_eq!(session.last_seen_at, later);
    }

    #[test]
    fn the_token_digest_is_never_serialized() {
        // A session list is returned to the client; it must not carry the
        // material needed to impersonate the device.
        let json = serde_json::to_string(&session()).unwrap();
        assert!(!json.contains("digest"), "{json}");
    }

    #[test]
    fn a_blank_device_label_gets_a_placeholder() {
        let session = Session::new(Uuid::new_v4(), "d".to_string(), "   ", 30);
        assert_eq!(session.device_label, "Unknown device");
    }

    #[test]
    fn a_long_device_label_is_truncated() {
        // User-controlled text that ends up in a list needs a bound.
        let session = Session::new(Uuid::new_v4(), "d".to_string(), &"x".repeat(500), 30);
        assert_eq!(session.device_label.chars().count(), 80);
    }

    #[test]
    fn lifetimes_are_clamped_to_something_reasonable() {
        let forever = Session::new(Uuid::new_v4(), "d".to_string(), "pc", 100_000);
        assert!(forever.expires_at <= Utc::now() + Duration::days(366));

        let negative = Session::new(Uuid::new_v4(), "d".to_string(), "pc", -5);
        assert!(negative.expires_at > Utc::now());
    }

    #[test]
    fn a_summary_marks_the_current_session() {
        let session = session();
        assert!(session.summary(true).current);
        assert!(!session.summary(false).current);
    }
}
