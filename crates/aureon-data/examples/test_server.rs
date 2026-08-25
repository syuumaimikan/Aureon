//! Start a throwaway PostgreSQL and hold it open.
//!
//! Lets the API be exercised against a real database without installing one:
//!
//! ```text
//! cargo run -p aureon-data --example test-server -- ./.tmp/pgdata
//! ```
//!
//! It prints a `DATABASE_URL` and then waits. Because the data directory is
//! given rather than temporary, stopping the API and starting it again talks
//! to the same database — which is the only way to prove accounts actually
//! survive a restart.

use std::path::PathBuf;

use postgresql_embedded::{PostgreSQL, Settings};

const DATABASE: &str = "aureon_db";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".tmp/pgdata"));

    let settings = Settings {
        data_dir: data_dir.clone(),
        // Share the binaries the integration tests already downloaded.
        installation_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.tmp/postgresql"),
        releases_url: "https://github.com/zonkyio/embedded-postgres-binaries".to_string(),
        // A fixed port keeps the printed URL stable across restarts of this
        // helper, which matters when a shell script holds onto it.
        port: std::env::var("AUREON_TEST_PG_PORT")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(54329),
        temporary: false,
        ..Settings::default()
    };

    let mut server = PostgreSQL::new(settings);
    server.setup().await?;
    server.start().await?;

    if !server.database_exists(DATABASE).await? {
        server.create_database(DATABASE).await?;
    }

    println!("DATABASE_URL={}", server.settings().url(DATABASE));
    println!("data_dir={}", data_dir.display());
    println!("ready");

    // Hold the server open until the process is killed. Dropping it here
    // would stop Postgres the moment the URL was printed.
    std::future::pending::<()>().await;
    Ok(())
}
