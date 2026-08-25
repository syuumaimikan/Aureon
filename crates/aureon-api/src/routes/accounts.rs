//! Sign-up, sign-in, and everything that belongs to an account.
//!
//! Favourites, the AI watchlist, settings, and alerts all live behind
//! [`AuthenticatedAccount`], so none of them can be reached without a live
//! session.

use std::sync::Arc;

use aureon_account::{
    Account, AccountError, AccountSettings, Alert, InstrumentRef, SessionSummary,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{auth::AuthenticatedAccount, error::ApiError, state::AppState};

/// Header a client may send to label its session in the device list.
const DEVICE_HEADER: &str = "x-aureon-device";

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub display_name: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

/// The response to a successful sign-in.
///
/// The token is the only copy: it is not stored server-side in plaintext and
/// cannot be retrieved again.
#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub account: Account,
    pub session_id: Uuid,
    pub expires_at: chrono::DateTime<chrono::Utc>,
}

pub async fn register(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<RegisterRequest>,
) -> Result<Json<AuthResponse>, ApiError> {
    let result = state
        .accounts
        .register(
            &payload.email,
            &payload.display_name,
            &payload.password,
            &device_label(&headers),
        )
        .await
        .map_err(map_account_error)?;

    Ok(Json(AuthResponse {
        token: result.token,
        session_id: result.session.id,
        expires_at: result.session.expires_at,
        account: result.account,
    }))
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<LoginRequest>,
) -> Result<Json<AuthResponse>, ApiError> {
    let result = state
        .accounts
        .sign_in(&payload.email, &payload.password, &device_label(&headers))
        .await
        .map_err(map_account_error)?;

    Ok(Json(AuthResponse {
        token: result.token,
        session_id: result.session.id,
        expires_at: result.session.expires_at,
        account: result.account,
    }))
}

#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub ok: bool,
}

pub async fn logout(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<StatusResponse>, ApiError> {
    let ok = state
        .accounts
        .sign_out(caller.session.id)
        .await
        .map_err(map_account_error)?;
    Ok(Json(StatusResponse { ok }))
}

pub async fn me(caller: AuthenticatedAccount) -> Json<Account> {
    Json(caller.account)
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

/// Change a password. Every other session ends.
pub async fn change_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    caller: AuthenticatedAccount,
    Json(payload): Json<ChangePasswordRequest>,
) -> Result<Json<AuthResponse>, ApiError> {
    let result = state
        .accounts
        .change_password(
            caller.id(),
            &payload.current_password,
            &payload.new_password,
            &device_label(&headers),
        )
        .await
        .map_err(map_account_error)?;

    Ok(Json(AuthResponse {
        token: result.token,
        session_id: result.session.id,
        expires_at: result.session.expires_at,
        account: result.account,
    }))
}

#[derive(Debug, Serialize)]
pub struct SessionsResponse {
    pub sessions: Vec<SessionSummary>,
}

/// Signed-in devices, so a user can see and revoke them.
pub async fn list_sessions(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<SessionsResponse>, ApiError> {
    let sessions = state
        .accounts
        .sessions(caller.id())
        .await
        .map_err(map_account_error)?
        .into_iter()
        .map(|session| {
            let current = session.id == caller.session.id;
            session.summary(current)
        })
        .collect();

    Ok(Json(SessionsResponse { sessions }))
}

pub async fn revoke_session(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(session_id): Path<Uuid>,
) -> Result<Json<StatusResponse>, ApiError> {
    let ok = state
        .accounts
        .revoke_session(caller.id(), session_id)
        .await
        .map_err(map_account_error)?;
    Ok(Json(StatusResponse { ok }))
}

// ------------------------------------------------------------------ settings

#[derive(Debug, Serialize)]
pub struct SettingsResponse {
    pub settings: AccountSettings,
    /// Watchlist entries dropped because the limit was lowered.
    pub dropped_from_watchlist: Vec<InstrumentRef>,
    pub max_ai_watchlist_limit: usize,
}

pub async fn get_settings(caller: AuthenticatedAccount) -> Json<SettingsResponse> {
    Json(SettingsResponse {
        settings: caller.account.settings.clone(),
        dropped_from_watchlist: Vec::new(),
        max_ai_watchlist_limit: aureon_account::MAX_AI_WATCHLIST_LIMIT,
    })
}

pub async fn update_settings(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(settings): Json<AccountSettings>,
) -> Result<Json<SettingsResponse>, ApiError> {
    let (account, dropped) = state
        .accounts
        .update_settings(caller.id(), settings)
        .await
        .map_err(map_account_error)?;

    Ok(Json(SettingsResponse {
        settings: account.settings,
        dropped_from_watchlist: dropped,
        max_ai_watchlist_limit: aureon_account::MAX_AI_WATCHLIST_LIMIT,
    }))
}

// ----------------------------------------------------------------- watchlist

#[derive(Debug, Deserialize)]
pub struct InstrumentPayload {
    pub symbol: String,
    pub asset_class: String,
    #[serde(default)]
    pub exchange: Option<String>,
}

impl From<InstrumentPayload> for InstrumentRef {
    fn from(payload: InstrumentPayload) -> Self {
        InstrumentRef::new(
            &payload.symbol,
            &payload.asset_class,
            payload.exchange.as_deref(),
        )
    }
}

#[derive(Debug, Serialize)]
pub struct ListsResponse {
    pub favorites: Vec<InstrumentRef>,
    pub ai_watchlist: Vec<InstrumentRef>,
    pub ai_watchlist_limit: usize,
}

fn lists(account: &Account) -> ListsResponse {
    ListsResponse {
        favorites: account.favorites.clone(),
        ai_watchlist: account.ai_watchlist.clone(),
        ai_watchlist_limit: account.settings.ai_watchlist_limit,
    }
}

pub async fn get_lists(caller: AuthenticatedAccount) -> Json<ListsResponse> {
    Json(lists(&caller.account))
}

pub async fn add_favorite(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(payload): Json<InstrumentPayload>,
) -> Result<Json<ListsResponse>, ApiError> {
    let account = state
        .accounts
        .add_favorite(caller.id(), payload.into())
        .await
        .map_err(map_account_error)?;
    Ok(Json(lists(&account)))
}

pub async fn remove_favorite(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(payload): Json<InstrumentPayload>,
) -> Result<Json<ListsResponse>, ApiError> {
    let account = state
        .accounts
        .remove_favorite(caller.id(), &payload.into())
        .await
        .map_err(map_account_error)?;
    Ok(Json(lists(&account)))
}

pub async fn add_to_watchlist(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(payload): Json<InstrumentPayload>,
) -> Result<Json<ListsResponse>, ApiError> {
    let account = state
        .accounts
        .add_to_watchlist(caller.id(), payload.into())
        .await
        .map_err(map_account_error)?;
    Ok(Json(lists(&account)))
}

pub async fn remove_from_watchlist(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(payload): Json<InstrumentPayload>,
) -> Result<Json<ListsResponse>, ApiError> {
    let account = state
        .accounts
        .remove_from_watchlist(caller.id(), &payload.into())
        .await
        .map_err(map_account_error)?;
    Ok(Json(lists(&account)))
}

// -------------------------------------------------------------------- alerts

#[derive(Debug, Deserialize)]
pub struct AlertQuery {
    #[serde(default)]
    pub unread_only: bool,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct AlertsResponse {
    pub alerts: Vec<Alert>,
    pub unread_count: usize,
}

pub async fn list_alerts(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Query(query): Query<AlertQuery>,
) -> Result<Json<AlertsResponse>, ApiError> {
    // The unread count is over the whole inbox, not the returned page: a badge
    // that only counted what fit on screen would be wrong exactly when it
    // matters.
    let unread_count = state
        .notifications
        .list_alerts(caller.id(), true)
        .await
        .map_err(map_account_error)?
        .len();

    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let alerts = state
        .notifications
        .list_alerts(caller.id(), query.unread_only)
        .await
        .map_err(map_account_error)?
        .into_iter()
        .take(limit)
        .collect();

    Ok(Json(AlertsResponse {
        alerts,
        unread_count,
    }))
}

pub async fn mark_alert_read(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(alert_id): Path<Uuid>,
) -> Result<Json<StatusResponse>, ApiError> {
    let ok = state
        .notifications
        .mark_read(caller.id(), alert_id)
        .await
        .map_err(map_account_error)?;
    Ok(Json(StatusResponse { ok }))
}

pub async fn mark_all_alerts_read(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<StatusResponse>, ApiError> {
    state
        .notifications
        .mark_all_read(caller.id())
        .await
        .map_err(map_account_error)?;
    Ok(Json(StatusResponse { ok: true }))
}

// ------------------------------------------------------------ push devices

#[derive(Debug, Serialize)]
pub struct PushKeyResponse {
    /// True when this deployment can send push notifications at all.
    pub enabled: bool,
    /// The VAPID public key, for `applicationServerKey`. Empty when disabled.
    pub public_key: String,
}

/// The key a browser needs before it can subscribe.
///
/// Unauthenticated: it is a public key, and the client needs it to decide
/// whether to offer the permission prompt at all.
pub async fn push_key(State(state): State<Arc<AppState>>) -> Json<PushKeyResponse> {
    Json(match &state.push {
        Some(sender) => PushKeyResponse {
            enabled: true,
            public_key: sender.public_key().to_string(),
        },
        None => PushKeyResponse {
            enabled: false,
            public_key: String::new(),
        },
    })
}

#[derive(Debug, Deserialize)]
pub struct SubscribeRequest {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

/// Register this device for notifications.
pub async fn subscribe_push(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    headers: HeaderMap,
    Json(request): Json<SubscribeRequest>,
) -> Result<Json<StatusResponse>, ApiError> {
    if request.endpoint.trim().is_empty() {
        return Err(ApiError::BadRequest("endpoint is required".to_string()));
    }
    // Rejected here rather than at send time: a subscription that can never be
    // encrypted to would sit in the table looking healthy and silently fail
    // every push.
    if !request.endpoint.starts_with("https://") {
        return Err(ApiError::BadRequest(
            "a push endpoint must be https".to_string(),
        ));
    }

    let subscription = aureon_account::PushSubscription {
        id: Uuid::new_v4(),
        account_id: caller.id(),
        endpoint: request.endpoint.trim().to_string(),
        p256dh: request.p256dh.trim().to_string(),
        auth: request.auth.trim().to_string(),
        device_label: device_label(&headers),
        created_at: chrono::Utc::now(),
        last_sent_at: None,
    };

    // Encrypting a probe payload proves the keys work now, rather than
    // discovering at the first alert that this device can never be reached.
    aureon_notify::encrypt::encrypt(
        &aureon_notify::SubscriptionKeys {
            p256dh: subscription.p256dh.clone(),
            auth: subscription.auth.clone(),
        },
        b"probe",
    )
    .map_err(|error| ApiError::BadRequest(format!("subscription keys are unusable: {error}")))?;

    state
        .notifications
        .upsert_subscription(&subscription)
        .await
        .map_err(map_account_error)?;

    Ok(Json(StatusResponse { ok: true }))
}

#[derive(Debug, Deserialize)]
pub struct UnsubscribeRequest {
    pub endpoint: String,
}

pub async fn unsubscribe_push(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<UnsubscribeRequest>,
) -> Result<Json<StatusResponse>, ApiError> {
    // Scoped to the caller's own subscriptions, so an endpoint belonging to
    // someone else cannot be removed by guessing it.
    let owned = state
        .notifications
        .list_subscriptions(caller.id())
        .await
        .map_err(map_account_error)?
        .into_iter()
        .any(|subscription| subscription.endpoint == request.endpoint);

    if !owned {
        return Ok(Json(StatusResponse { ok: false }));
    }

    let ok = state
        .notifications
        .delete_subscription(&request.endpoint)
        .await
        .map_err(map_account_error)?;
    Ok(Json(StatusResponse { ok }))
}

#[derive(Debug, Serialize)]
pub struct PushDevicesResponse {
    pub devices: Vec<aureon_account::PushSubscription>,
}

pub async fn list_push_devices(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<PushDevicesResponse>, ApiError> {
    let devices = state
        .notifications
        .list_subscriptions(caller.id())
        .await
        .map_err(map_account_error)?;
    Ok(Json(PushDevicesResponse { devices }))
}

#[derive(Debug, Serialize)]
pub struct ScanResponse {
    pub scanned: usize,
    pub raised: usize,
    pub alerts: Vec<Alert>,
}

/// Check this account's instruments now, rather than waiting for the
/// background sweep. Used by the UI's manual refresh.
pub async fn scan_alerts(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<ScanResponse>, ApiError> {
    let outcome = crate::services::scan_account_alerts(&state, &caller.account).await;
    Ok(Json(ScanResponse {
        scanned: outcome.scanned,
        raised: outcome.raised.len(),
        alerts: outcome.raised,
    }))
}

// ------------------------------------------------------------------- helpers

fn device_label(headers: &HeaderMap) -> String {
    headers
        .get(DEVICE_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("Unknown device")
        .to_string()
}

/// Map an account error onto an HTTP status.
///
/// [`AccountError::InvalidCredentials`] deliberately carries no detail, and
/// this preserves that: the client is told the pair is wrong, not which half.
fn map_account_error(error: AccountError) -> ApiError {
    match error {
        AccountError::InvalidCredentials => ApiError::Unauthorized(error.to_string()),
        AccountError::InvalidSession | AccountError::SessionExpired => {
            ApiError::Unauthorized(error.to_string())
        }
        AccountError::EmailTaken
        | AccountError::WeakPassword(_)
        | AccountError::Invalid(_)
        | AccountError::LimitReached(_) => ApiError::BadRequest(error.to_string()),
        AccountError::NotFound => ApiError::BadRequest(error.to_string()),
        AccountError::Storage(_) | AccountError::Crypto(_) => {
            // The detail could describe internal storage; keep it in the log.
            tracing::error!(error = %error, "account operation failed");
            ApiError::Internal("account operation failed")
        }
    }
}
