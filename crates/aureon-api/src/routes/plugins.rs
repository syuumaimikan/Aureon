//! Installing, reviewing, and exporting strategy plugins.
//!
//! A plugin is a JSON document of trading rules — no code — so installing one
//! cannot run anything the strategy engine does not already do. What it *can*
//! do is place orders, which is why `/review` exists as a separate endpoint:
//! a client is expected to show what a bundle is permitted to do before asking
//! the user to install it.
//!
//! Two safety properties are enforced here rather than trusted to the client:
//! every installed strategy arrives disabled, and installing over an existing
//! plugin is refused rather than silently replacing rules the user approved.

use std::sync::Arc;

use aureon_strategy::{
    plugin::{InstalledPlugin, PluginManifest, PluginReview},
    store::StoreError,
    Strategy,
};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::AuthenticatedAccount, error::ApiError, security::require_api_key, state::AppState,
};

#[derive(Debug, Serialize)]
pub struct PluginListResponse {
    pub installed: Vec<InstalledPlugin>,
}

pub async fn list_plugins(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<PluginListResponse>, ApiError> {
    let installed = state.strategies.list_plugins(caller.id()).await?;
    Ok(Json(PluginListResponse { installed }))
}

/// Check a bundle without installing it.
///
/// Deliberately unauthenticated and free of side effects: this is how a client
/// shows an install screen, and refusing to describe a file until someone signs
/// in would only encourage installing it unread.
pub async fn review_plugin(Json(manifest): Json<PluginManifest>) -> Json<PluginReview> {
    Json(manifest.review())
}

#[derive(Debug, Serialize)]
pub struct InstallResponse {
    pub plugin: InstalledPlugin,
    /// The strategies as stored — namespaced, and every one switched off.
    pub strategies: Vec<Strategy>,
    /// Things the user should read. Not blocking, but never silent.
    pub warnings: Vec<String>,
}

pub async fn install_plugin(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    headers: HeaderMap,
    Json(manifest): Json<PluginManifest>,
) -> Result<Json<InstallResponse>, ApiError> {
    require_api_key(&headers, &state)?;

    let plan = manifest.install_plan().map_err(|review| {
        ApiError::BadRequest(format!(
            "this plugin cannot be installed: {}",
            review
                .issues
                .iter()
                .map(|issue| format!("{}: {}", issue.field, issue.message))
                .collect::<Vec<_>>()
                .join("; ")
        ))
    })?;

    let plugin = state
        .strategies
        .install_plugin(caller.id(), &manifest, &plan)
        .await?;

    Ok(Json(InstallResponse {
        plugin,
        strategies: plan.strategies,
        warnings: plan.warnings,
    }))
}

#[derive(Debug, Serialize)]
pub struct UninstallResponse {
    pub uninstalled: bool,
    /// How many bots went with it.
    pub strategies_removed: usize,
}

pub async fn uninstall_plugin(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<UninstallResponse>, ApiError> {
    require_api_key(&headers, &state)?;

    let strategies_removed = state.strategies.uninstall_plugin(caller.id(), &id).await?;
    Ok(Json(UninstallResponse {
        uninstalled: true,
        strategies_removed,
    }))
}

#[derive(Debug, Deserialize)]
pub struct ExportRequest {
    /// Id for the bundle, e.g. `my-pack`.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// Which of the caller's strategies to include. Empty means all of them.
    #[serde(default)]
    pub strategy_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ExportResponse {
    pub manifest: PluginManifest,
    /// The same document as text, ready to save to a file.
    pub json: String,
    /// What the bundle would be permitted to do, so the author can check they
    /// are not sharing something more permissive than they meant to.
    pub review: PluginReview,
}

/// Package the caller's own bots into a shareable bundle.
pub async fn export_plugin(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<ExportRequest>,
) -> Result<Json<ExportResponse>, ApiError> {
    let owned = state.strategies.list_strategies(caller.id()).await?;

    let selected: Vec<Strategy> = if request.strategy_ids.is_empty() {
        owned
    } else {
        let mut selected = Vec::new();
        for id in &request.strategy_ids {
            let found = owned
                .iter()
                .find(|strategy| &strategy.id == id)
                .ok_or_else(|| {
                    ApiError::BadRequest(format!("you have no strategy with id {id}"))
                })?;
            selected.push(found.clone());
        }
        selected
    };

    if selected.is_empty() {
        return Err(ApiError::BadRequest(
            "there are no strategies to export".to_string(),
        ));
    }

    // A strategy that came from someone else's plugin keeps their id, which
    // would collide on re-import and re-attribute their work. Strip the
    // namespace and leave the author alone.
    let strategies = selected
        .into_iter()
        .map(|mut strategy| {
            if let Some((_, own)) = strategy
                .id
                .split_once(aureon_strategy::plugin::ID_SEPARATOR)
            {
                strategy.id = own.to_string();
            }
            // Exported bots are off, the same as installed ones: a bundle
            // should not arrive at the next person already running.
            strategy.enabled = false;
            strategy
        })
        .collect();

    let mut manifest = PluginManifest::from_strategies(request.id, request.name, strategies);
    manifest.description = request.description;
    manifest.author = caller.account.display_name.clone();
    manifest.tags = request.tags;
    manifest.homepage = request.homepage;
    if let Some(version) = request.version {
        manifest.version = version;
    }

    let review = manifest.review();
    if !review.valid {
        return Err(ApiError::BadRequest(format!(
            "this bundle is not exportable: {}",
            review
                .issues
                .iter()
                .map(|issue| format!("{}: {}", issue.field, issue.message))
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }

    let json = manifest
        .to_json()
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;

    Ok(Json(ExportResponse {
        manifest,
        json,
        review,
    }))
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::StrategyNotFound(_) | StoreError::PluginNotFound(_) => {
                ApiError::BadRequest(error.to_string())
            }
            StoreError::PluginAlreadyInstalled(ref id) => ApiError::BadRequest(format!(
                "'{id}' is already installed. Uninstall it first — replacing it silently \
                 would change what its bots do without you seeing the new rules."
            )),
            StoreError::Backend(message) => ApiError::InternalMessage(message),
        }
    }
}
