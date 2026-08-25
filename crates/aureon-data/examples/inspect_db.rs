//! One-off: look at what is actually in the accounts table.

use sqlx::{PgPool, Row};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::args().nth(1).expect("pass the database url");
    let pool = PgPool::connect(&url).await?;

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema = 'public' ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await?;
    println!("tables: {tables:?}");

    let applied: Vec<(i64, String)> =
        sqlx::query_as("SELECT version, description FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await?;
    println!("applied migrations:");
    for (version, description) in &applied {
        println!("  {version} {description}");
    }

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts")
        .fetch_one(&pool)
        .await
        .unwrap_or(-1);
    println!("accounts rows: {count}");

    let rows = sqlx::query("SELECT email, password_hash, favorites FROM accounts")
        .fetch_all(&pool)
        .await?;
    for row in rows {
        let email: String = row.get("email");
        let hash: String = row.get("password_hash");
        let favorites: serde_json::Value = row.get("favorites");
        println!(
            "  {email} | hash_len={} hash_prefix={} | favorites={favorites}",
            hash.len(),
            hash.chars().take(20).collect::<String>()
        );
    }

    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM account_sessions")
        .fetch_one(&pool)
        .await
        .unwrap_or(-1);
    println!("session rows: {sessions}");

    Ok(())
}
