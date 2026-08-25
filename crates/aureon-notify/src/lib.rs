//! Web Push delivery.
//!
//! The alert engine decides *what* is worth telling a user about; this crate
//! is only concerned with getting it to their device when the app is closed.
//! The two are separate because an alert is worth recording whether or not it
//! can be delivered — the inbox is the source of truth, and a push is a best
//! effort on top of it.
//!
//! ```no_run
//! use aureon_notify::{PushMessage, PushSender, PushSubscription, VapidKey};
//!
//! # async fn send() -> Result<(), Box<dyn std::error::Error>> {
//! let key = VapidKey::generate("mailto:ops@example.com");
//! let sender = PushSender::new(key);
//!
//! let subscription = PushSubscription {
//!     endpoint: "https://fcm.googleapis.com/fcm/send/abc".to_string(),
//!     p256dh: "…".to_string(),
//!     auth: "…".to_string(),
//! };
//!
//! sender
//!     .send(&subscription, &PushMessage::new("AAPL", "up 6% in the last hour"))
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! # What is not sent
//!
//! A push payload passes through a service Aureon does not control, and is
//! stored there until the device collects it. So it carries a symbol, a
//! direction and a headline — never a balance, a position size, or an order.
//! Anything that would matter if it leaked stays behind the authenticated API,
//! which the app calls when the notification is opened.

pub mod encrypt;
pub mod error;
pub mod vapid;

use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use encrypt::{SubscriptionKeys, MAX_PAYLOAD};
pub use error::{NotifyError, Result};
pub use vapid::VapidKey;

/// One device's subscription, exactly as the browser reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushSubscription {
    /// Where to POST. Also the identity of the subscription: a browser issues
    /// a new endpoint rather than reusing one, so this is the natural key.
    pub endpoint: String,
    /// The device's public key, base64url.
    pub p256dh: String,
    /// The 16-byte shared secret, base64url.
    pub auth: String,
}

impl PushSubscription {
    fn keys(&self) -> SubscriptionKeys {
        SubscriptionKeys {
            p256dh: self.p256dh.clone(),
            auth: self.auth.clone(),
        }
    }
}

/// How urgently a push service should deliver.
///
/// A price alert is `High`: delivering it an hour late is worse than not
/// delivering it, because the user will act on stale information.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    VeryLow,
    Low,
    #[default]
    Normal,
    High,
}

impl Urgency {
    fn as_str(&self) -> &'static str {
        match self {
            Self::VeryLow => "very-low",
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }
}

/// What the device shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushMessage {
    pub title: String,
    pub body: String,
    /// Where to go when it is tapped, relative to the app's origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Notifications sharing a tag replace each other on the device, so a
    /// symbol that moves repeatedly leaves one notification rather than ten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip)]
    pub urgency: Urgency,
    /// How long the push service should hold it for a device that is offline.
    #[serde(skip)]
    pub ttl: Duration,
}

impl PushMessage {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            url: None,
            tag: None,
            urgency: Urgency::Normal,
            // A market alert older than this is not worth waking someone for:
            // the move it describes has already happened and moved on.
            ttl: Duration::from_secs(30 * 60),
        }
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    pub fn with_urgency(mut self, urgency: Urgency) -> Self {
        self.urgency = urgency;
        self
    }
}

/// Posts encrypted messages to push services.
#[derive(Debug, Clone)]
pub struct PushSender {
    key: VapidKey,
    client: reqwest::Client,
}

impl PushSender {
    pub fn new(key: VapidKey) -> Self {
        Self {
            key,
            client: reqwest::Client::builder()
                // A slow push service must not hold a request thread while a
                // user waits for their alert list to load.
                .timeout(Duration::from_secs(10))
                .build()
                .expect("push client should build"),
        }
    }

    /// The public key a browser needs as `applicationServerKey`.
    pub fn public_key(&self) -> &str {
        self.key.public_b64()
    }

    /// Deliver one message to one device.
    ///
    /// [`NotifyError::Expired`] means the subscription is dead and should be
    /// deleted — retrying a gone endpoint is how a sender gets rate limited.
    pub async fn send(&self, subscription: &PushSubscription, message: &PushMessage) -> Result<()> {
        let payload =
            serde_json::to_vec(message).map_err(|error| NotifyError::Crypto(error.to_string()))?;
        let body = encrypt::encrypt(&subscription.keys(), &payload)?;

        let authorization = self
            .key
            .authorization_header(&subscription.endpoint, chrono::Utc::now())?;

        let response = self
            .client
            .post(&subscription.endpoint)
            .header("authorization", authorization)
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .header("ttl", message.ttl.as_secs().to_string())
            .header("urgency", message.urgency.as_str())
            .body(body)
            .send()
            .await
            .map_err(|error| NotifyError::Transport(error.to_string()))?;

        let status = response.status();
        if status.is_success() {
            return Ok(());
        }

        // 404 and 410 both mean the subscription is gone. Some services use
        // one, some the other, and treating either as a transient failure
        // leaves dead endpoints being retried forever.
        if status.as_u16() == 404 || status.as_u16() == 410 {
            return Err(NotifyError::Expired);
        }

        let body = response.text().await.unwrap_or_default();
        Err(NotifyError::Rejected {
            status: status.as_u16(),
            body: body.chars().take(300).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_serializes_to_what_a_service_worker_reads() {
        let message = PushMessage::new("AAPL", "up 6% in the last hour")
            .with_tag("AAPL")
            .with_url("/?symbol=AAPL");

        let json: serde_json::Value =
            serde_json::from_slice(&serde_json::to_vec(&message).unwrap()).unwrap();
        assert_eq!(json["title"], "AAPL");
        assert_eq!(json["body"], "up 6% in the last hour");
        assert_eq!(json["tag"], "AAPL");
        assert_eq!(json["url"], "/?symbol=AAPL");
    }

    #[test]
    fn transport_settings_stay_out_of_the_payload() {
        // TTL and urgency are HTTP headers. Serializing them would waste
        // payload budget and confuse a service worker reading the JSON.
        let message = PushMessage::new("t", "b").with_urgency(Urgency::High);
        let json = serde_json::to_string(&message).unwrap();
        assert!(!json.contains("urgency"));
        assert!(!json.contains("ttl"));
    }

    #[test]
    fn absent_fields_are_omitted_rather_than_sent_as_null() {
        // Payload budget is one AES record; empty keys are not free.
        let json = serde_json::to_string(&PushMessage::new("t", "b")).unwrap();
        assert!(!json.contains("url"));
        assert!(!json.contains("tag"));
    }

    #[test]
    fn a_default_alert_expires_rather_than_arriving_stale() {
        // A price move delivered hours later invites acting on a market that
        // has already moved on.
        let message = PushMessage::new("t", "b");
        assert!(message.ttl <= Duration::from_secs(60 * 60));
        assert!(message.ttl > Duration::from_secs(60));
    }

    #[test]
    fn urgency_uses_the_spelling_the_header_requires() {
        assert_eq!(Urgency::VeryLow.as_str(), "very-low");
        assert_eq!(Urgency::High.as_str(), "high");
    }

    #[test]
    fn a_realistic_alert_fits_in_one_record() {
        // The encryption refuses anything larger, so an alert that could not
        // fit would be recorded in the inbox and never delivered.
        let message = PushMessage::new(
            "7203 · トヨタ自動車",
            "AI予測: 今後24時間で下落の可能性 (確信度 72%)。直近1時間で-6.2%。",
        )
        .with_tag("7203")
        .with_url("/?symbol=7203&asset_class=stock&exchange=TSE");

        let payload = serde_json::to_vec(&message).unwrap();
        assert!(
            payload.len() <= MAX_PAYLOAD,
            "a Japanese alert is {} bytes, over the {MAX_PAYLOAD}-byte limit",
            payload.len()
        );
    }
}
