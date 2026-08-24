//! The standalone Aureon server.
//!
//! Thin by design: everything it does lives in the library, so the desktop and
//! mobile apps embed exactly the same server rather than a parallel copy of it.

use aureon_api::{serve, ServerConfig};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,aureon_api=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    serve(ServerConfig::from_env()).await
}
