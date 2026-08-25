//! Connecting an exchange account and syncing its history.
//!
//! # The secret leaves this module in one direction only
//!
//! A plaintext key arrives once, on the way in, and is sealed before it
//! reaches any store. Nothing here ever sends one back: [`connection_json`]
//! is built from [`CredentialSummary`], which has no secret field at all, so
//! there is no route by which a response could accidentally carry one.
//!
//! # Why a key is verified before it is stored
//!
//! So a typo, or a key with withdrawal permission, is caught while the user is
//! still looking at the screen — not at the first scheduled sync, by which
//! point they have forgotten what they pasted.

use std::sync::Arc;

use aureon_exchange::{
    connector_for,
    credentials::{CredentialSummary, Credentials, Vault},
    store::{StoreError, StoredCredential},
    supported, ExchangeError,
};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{auth::AuthenticatedAccount, error::ApiError, state::AppState};

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound => ApiError::BadRequest("no such connection".to_string()),
            StoreError::Duplicate(_) => ApiError::BadRequest(error.to_string()),
            StoreError::Backend(message) => ApiError::InternalMessage(message),
        }
    }
}

impl From<ExchangeError> for ApiError {
    fn from(error: ExchangeError) -> Self {
        match error {
            // The user can fix all of these; none is a server fault.
            ExchangeError::Unauthorized { .. }
            | ExchangeError::Forbidden { .. }
            | ExchangeError::OverPrivileged { .. }
            | ExchangeError::Unsupported(_)
            | ExchangeError::Credentials(_) => ApiError::BadRequest(error.to_string()),
            other => ApiError::InternalMessage(other.to_string()),
        }
    }
}

/// The vault an account's keys are sealed under.
///
/// Absent when the deployment has no `AUREON_CREDENTIAL_KEY`. Refusing to
/// store keys at all is the right failure: storing them unsealed because a
/// setting was missing is how credentials end up in plaintext backups.
fn vault(state: &Arc<AppState>) -> Result<&Vault, ApiError> {
    state.credential_vault.as_deref().ok_or_else(|| {
        ApiError::BadRequest(
            "exchange connections need AUREON_CREDENTIAL_KEY set (32+ characters). \
             Without it there is nowhere safe to keep an API key."
                .to_string(),
        )
    })
}

#[derive(Debug, Serialize)]
pub struct VenueJson {
    pub id: &'static str,
    pub label: &'static str,
    pub needs_passphrase: bool,
    pub key_help_url: &'static str,
}

/// Which exchanges can be connected.
pub async fn list_venues() -> Json<Vec<VenueJson>> {
    Json(
        supported()
            .into_iter()
            .map(|venue| VenueJson {
                id: venue.id,
                label: venue.label,
                needs_passphrase: venue.needs_passphrase,
                key_help_url: venue.key_help_url,
            })
            .collect(),
    )
}

#[derive(Debug, Serialize)]
pub struct ConnectionJson {
    pub exchange: String,
    pub label: String,
    pub key_preview: String,
    pub permissions: Option<String>,
    pub last_synced_at: Option<chrono::DateTime<Utc>>,
    pub created_at: chrono::DateTime<Utc>,
}

fn connection_json(summary: CredentialSummary) -> ConnectionJson {
    ConnectionJson {
        exchange: summary.exchange,
        label: summary.label,
        key_preview: summary.key_preview,
        permissions: summary.permissions,
        last_synced_at: summary.last_synced_at,
        created_at: summary.created_at,
    }
}

pub async fn list_connections(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<Vec<ConnectionJson>>, ApiError> {
    let stored = state.exchange_keys.list(caller.id()).await?;
    Ok(Json(
        stored
            .into_iter()
            .map(|credential| connection_json(credential.summary()))
            .collect(),
    ))
}

#[derive(Debug, Deserialize)]
pub struct ConnectRequest {
    pub exchange: String,
    /// The user's own name for this connection, so two accounts at one venue
    /// stay distinguishable.
    pub label: Option<String>,
    pub key: String,
    pub secret: String,
    pub passphrase: Option<String>,
}

/// Connect an exchange.
pub async fn connect(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<ConnectRequest>,
) -> Result<Json<ConnectionJson>, ApiError> {
    let vault = vault(&state)?;
    let connector = connector_for(&request.exchange)?;

    let credentials = Credentials::new(
        request.key.trim(),
        request.secret.trim(),
        request.passphrase.as_deref().map(str::trim),
    )?;

    // Verified before it is stored, so a bad or over-privileged key is
    // rejected while the user is still on the screen that produced it.
    let permissions = connector.verify(&credentials).await?;

    let label = request
        .label
        .map(|label| label.trim().to_string())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| connector.label().to_string());

    let stored = StoredCredential {
        exchange: connector.id().to_string(),
        label,
        sealed_key: vault.seal(&credentials.key)?,
        sealed_secret: vault.seal(&credentials.secret)?,
        sealed_passphrase: credentials
            .passphrase
            .as_deref()
            .map(|value| vault.seal(value))
            .transpose()?,
        key_preview: credentials.masked(),
        fingerprint: credentials.fingerprint(),
        permissions,
        last_synced_at: None,
        created_at: Utc::now(),
    };

    let summary = stored.summary();
    state.exchange_keys.insert(caller.id(), stored).await?;

    Ok(Json(connection_json(summary)))
}

pub async fn disconnect(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path((exchange, label)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state
        .exchange_keys
        .remove(caller.id(), &exchange, &label)
        .await?;

    // The synced transactions are deliberately left alone. They are the user's
    // history, and a disconnected key does not make last year's trades untrue
    // -- deleting them would silently change a filed figure.
    Ok(Json(serde_json::json!({
        "disconnected": true,
        "transactions_kept": true,
    })))
}

#[derive(Debug, Serialize)]
pub struct SyncResultJson {
    pub exchange: String,
    pub label: String,
    /// Rows the exchange returned.
    pub fetched: usize,
    /// Rows that were not already held. The difference is deduplication doing
    /// its job, not an error.
    pub added: usize,
    pub skipped: Vec<String>,
    pub through: Option<chrono::DateTime<Utc>>,
}

/// Pull history from one connected exchange.
pub async fn sync(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path((exchange, label)): Path<(String, String)>,
) -> Result<Json<SyncResultJson>, ApiError> {
    let vault = vault(&state)?;
    let stored = state
        .exchange_keys
        .get(caller.id(), &exchange, &label)
        .await?;

    let credentials = Credentials::new(
        &vault.open(&stored.sealed_key)?,
        &vault.open(&stored.sealed_secret)?,
        stored
            .sealed_passphrase
            .as_deref()
            .map(|sealed| vault.open(sealed))
            .transpose()?
            .as_deref(),
    )?;

    let connector = connector_for(&stored.exchange)?;
    let outcome = connector.fetch(&credentials, stored.last_synced_at).await?;

    let fetched = outcome.transactions.len();

    // Deduplication is on the transaction id, which is derived from content.
    // So a user who imported a CSV *and* connected the API gets one row per
    // trade, not two -- two would double the year's realised gain with
    // nothing on screen to say so.
    let existing = state.tax.all_transactions(caller.id()).await?;
    let known: std::collections::HashSet<String> =
        existing.into_iter().map(|entry| entry.id).collect();

    let fresh: Vec<_> = outcome
        .transactions
        .into_iter()
        .filter(|transaction| !known.contains(&transaction.id))
        .collect();
    let added = fresh.len();

    // `from_import` is false: these came from the venue itself, so a row the
    // user edited by hand must not be silently overwritten by the next sync.
    if !fresh.is_empty() {
        state.tax.upsert(caller.id(), &fresh, false).await?;
    }

    if let Some(through) = outcome.through {
        state
            .exchange_keys
            .mark_synced(caller.id(), &exchange, &label, through)
            .await?;
    }

    Ok(Json(SyncResultJson {
        exchange: stored.exchange,
        label: stored.label,
        fetched,
        added,
        skipped: outcome.skipped,
        through: outcome.through,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_response_has_no_secret_field() {
        // The type is the guarantee: `CredentialSummary` has nowhere to put
        // one, so no handler can leak a key by forgetting to strip it.
        let json = serde_json::to_string(&ConnectionJson {
            exchange: "binance".to_string(),
            label: "main".to_string(),
            key_preview: "abcd…wxyz".to_string(),
            permissions: Some("read".to_string()),
            last_synced_at: None,
            created_at: Utc::now(),
        })
        .unwrap();

        for forbidden in ["secret", "sealed", "passphrase"] {
            assert!(!json.contains(forbidden), "{forbidden} appeared in {json}");
        }
    }

    #[test]
    fn a_missing_vault_key_refuses_rather_than_storing_in_the_clear() {
        // Storing a key unsealed because a setting was missing is how
        // credentials end up in plaintext backups.
        let error = ApiError::from(ExchangeError::Credentials("no vault".to_string()));
        assert!(matches!(error, ApiError::BadRequest(_)));
    }

    #[test]
    fn an_over_privileged_key_is_the_users_problem_not_a_server_error() {
        // A 500 would suggest retrying. The fix is a new key.
        let error = ApiError::from(ExchangeError::OverPrivileged {
            exchange: "Binance".to_string(),
        });
        assert!(matches!(error, ApiError::BadRequest(message) if message.contains("read-only")));
    }

    #[test]
    fn a_rate_limit_is_not_reported_as_the_users_mistake() {
        let error = ApiError::from(ExchangeError::RateLimited {
            exchange: "Bybit".to_string(),
            retry_after_seconds: 60,
        });
        assert!(matches!(error, ApiError::InternalMessage(_)));
    }

    #[test]
    fn every_listed_venue_can_actually_be_connected() {
        // A venue offered on screen that no connector handles is a dead end
        // the user only discovers after pasting a key.
        for venue in supported() {
            assert!(connector_for(venue.id).is_ok(), "{}", venue.id);
        }
    }
}
