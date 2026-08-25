//! Generate the application-server key pair Web Push needs.
//!
//! ```text
//! cargo run -p aureon-api --bin vapid-keygen
//! ```
//!
//! Run once per deployment and keep the private half. Generating a new pair
//! invalidates every subscription every browser has ever accepted from this
//! server: those devices go quiet, and nothing reports an error, because from
//! the push service's side the requests are simply signed by a stranger.

use aureon_notify::VapidKey;

fn main() {
    let subject = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "mailto:admin@localhost".to_string());

    if !subject.starts_with("mailto:") && !subject.starts_with("https://") {
        eprintln!(
            "The subject must be a mailto: or https: URL — push services reject anything else."
        );
        eprintln!("Usage: vapid-keygen [mailto:you@example.com]");
        std::process::exit(1);
    }

    let key = VapidKey::generate(&subject);

    println!("# Add these to the environment the server runs in.");
    println!("# Keep the private key secret: it is what proves a push came from");
    println!("# this deployment, and it cannot be rotated without silently");
    println!("# disconnecting every device already subscribed.");
    println!();
    println!("VAPID_SUBJECT={subject}");
    println!("VAPID_PRIVATE_KEY={}", key.private_b64());
    println!();
    println!("# The public half, for reference. The app fetches it from");
    println!("# /api/v1/push/key, so it does not need to be configured.");
    println!("# VAPID_PUBLIC_KEY={}", key.public_b64());
}
