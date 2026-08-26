//! Setting up and running a demo session.
//!
//! # Why the mode lives here and not on the bot
//!
//! A bot has rules. Whether those rules are allowed to *fill* is a property
//! of the session, not of the bot, so turning auto mode off stops everything
//! at once rather than requiring each bot to be disabled in turn. That
//! matters at the moment a user wants it to: when they have decided the bot
//! is wrong and want it to stop now.

use std::sync::Arc;

use aureon_strategy::execution::ExecutionMode;
use aureon_strategy::presets::AUREON_AI_ID;
use aureon_strategy::session::{AiSymbol, DemoMode, DemoProgress, DemoSession};
use axum::{extract::State, Json};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    auth::AuthenticatedAccount,
    error::ApiError,
    security::ensure_paper_trading_enabled,
    services::{demo_book_id, refresh_paper_account_marks},
    state::AppState,
};

#[derive(Debug, Serialize)]
pub struct SessionResponse {
    /// `None` when the user has not started a run, which is what makes the
    /// setup screen appear.
    pub session: Option<DemoSession>,
    pub progress: Option<DemoProgress>,
    /// Present so a client can render a target in the right currency without
    /// a second request.
    pub base_currency: String,
    pub current_equity: f64,
}

async fn respond(
    state: &Arc<AppState>,
    caller: &AuthenticatedAccount,
    session: Option<DemoSession>,
) -> Result<Json<SessionResponse>, ApiError> {
    let book = demo_book_id(state, Some(caller.id()));
    let account = refresh_paper_account_marks(state, &book).await?;

    let progress = session
        .as_ref()
        .map(|session| session.progress(account.total_equity));

    Ok(Json(SessionResponse {
        session,
        progress,
        base_currency: account.base_currency.clone(),
        current_equity: account.total_equity,
    }))
}

pub async fn get_session(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<SessionResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    let session = state.strategies.demo_session(caller.id()).await?;
    respond(&state, &caller, session).await
}

#[derive(Debug, Deserialize)]
pub struct StartSessionRequest {
    pub target_amount: f64,
    pub target_date: DateTime<Utc>,
    /// Omitted means manual. A session that arrives without a mode must not
    /// start trading by itself.
    #[serde(default)]
    pub mode: DemoMode,
    #[serde(default)]
    pub bot_ids: Vec<String>,
    /// Instruments the built-in AI may trade, when it is one of the runners.
    #[serde(default)]
    pub ai_symbols: Vec<AiSymbol>,
    /// How realistically orders should fill.
    #[serde(default)]
    pub execution: ExecutionMode,
    #[serde(default = "default_latency")]
    pub execution_latency_seconds: i64,
    /// Reset the book to its starting balance as part of starting the run.
    ///
    /// Defaults to true: a new target measured against a book carrying an old
    /// run's positions would report progress that has nothing to do with the
    /// new plan.
    #[serde(default = "default_reset")]
    pub reset_book: bool,
}

fn default_reset() -> bool {
    true
}

fn default_latency() -> i64 {
    aureon_strategy::execution::DEFAULT_LATENCY_SECONDS
}

pub async fn start_session(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<StartSessionRequest>,
) -> Result<Json<SessionResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;

    let book = demo_book_id(&state, Some(caller.id()));

    let mut account = crate::services::load_paper_account(&state, &book).await?;
    if request.reset_book {
        account = aureon_paper_trading::PaperAccount::default();
        crate::services::save_paper_account(&state, &book, &account).await?;
    }

    // Validated against the balance the run will actually start from, so the
    // "already met" check means what it says.
    DemoSession::validate(
        request.target_amount,
        request.target_date,
        account.total_equity,
        Utc::now(),
    )
    .map_err(ApiError::BadRequest)?;

    let session = DemoSession {
        target_amount: request.target_amount,
        target_date: request.target_date,
        mode: request.mode,
        starting_equity: account.total_equity,
        started_at: Utc::now(),
        bot_ids: request.bot_ids,
        ai_symbols: request.ai_symbols,
        execution: request.execution,
        execution_latency_seconds: request.execution_latency_seconds,
    };

    state
        .strategies
        .save_demo_session(caller.id(), &session)
        .await?;

    respond(&state, &caller, Some(session)).await
}

#[derive(Debug, Deserialize)]
pub struct ModeRequest {
    pub mode: DemoMode,
    /// Replaces the bot list when given. Switching to auto with nothing to
    /// run is refused rather than accepted and left idle.
    #[serde(default)]
    pub bot_ids: Option<Vec<String>>,
    /// Replaces what the built-in AI trades, when given.
    #[serde(default)]
    pub ai_symbols: Option<Vec<AiSymbol>>,
    /// Switchable at any time, like the manual/auto choice it sits beside.
    #[serde(default)]
    pub execution: Option<ExecutionMode>,
    #[serde(default)]
    pub execution_latency_seconds: Option<i64>,
}

/// Switch between manual and auto. Allowed at any time, by design.
pub async fn set_mode(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<ModeRequest>,
) -> Result<Json<SessionResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;

    let mut session = state
        .strategies
        .demo_session(caller.id())
        .await?
        .ok_or_else(|| {
            ApiError::BadRequest(
                "there is no demo run to change the mode of; set a target first".to_string(),
            )
        })?;

    if let Some(bot_ids) = request.bot_ids {
        session.bot_ids = bot_ids;
    }
    if let Some(ai_symbols) = request.ai_symbols {
        session.ai_symbols = ai_symbols;
    }
    if let Some(execution) = request.execution {
        session.execution = execution;
    }
    if let Some(latency) = request.execution_latency_seconds {
        session.execution_latency_seconds =
            latency.clamp(1, aureon_strategy::execution::MAX_LATENCY_SECONDS);
    }

    // Refused rather than silently idling. "Auto mode is on and nothing is
    // happening" is a far worse thing for a user to be looking at than an
    // error that says which step they missed.
    if request.mode.is_auto() {
        if session.bot_ids.is_empty() {
            return Err(ApiError::BadRequest(
                "auto mode needs at least one bot to run. Create or select one first.".to_string(),
            ));
        }

        // Each named bot has to exist and be switched on. A list of ids that
        // resolve to nothing is the empty case wearing a disguise -- the
        // screen would say auto mode is running while nothing ever fills.
        let mut runnable = 0;
        for bot_id in &session.bot_ids {
            // The built-in AI is not stored on the account -- it is what auto
            // mode runs when the user has not written their own -- so it is
            // checked against what it was given to trade rather than against
            // the strategy table.
            if bot_id == AUREON_AI_ID {
                if session.ai_symbols.is_empty() {
                    return Err(ApiError::BadRequest(
                        "the AI needs at least one instrument to trade. \
                         Choose what it should work on first."
                            .to_string(),
                    ));
                }
                runnable += session.ai_symbols.len();
                continue;
            }

            match state.strategies.get_strategy(caller.id(), bot_id).await? {
                Some(strategy) if strategy.enabled => runnable += 1,
                Some(_) => {
                    return Err(ApiError::BadRequest(format!(
                        "the bot '{bot_id}' is switched off, so auto mode would have                          nothing to run. Enable it first."
                    )))
                }
                None => {
                    return Err(ApiError::BadRequest(format!(
                        "there is no bot called '{bot_id}' on this account"
                    )))
                }
            }
        }
        debug_assert!(runnable > 0);
    }

    session.mode = request.mode;
    state
        .strategies
        .save_demo_session(caller.id(), &session)
        .await?;

    respond(&state, &caller, Some(session)).await
}

/// End the run, so the setup screen asks again.
pub async fn end_session(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<SessionResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    state.strategies.clear_demo_session(caller.id()).await?;
    respond(&state, &caller, None).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_without_a_mode_is_manual() {
        // The safe reading of missing data is "do not trade by yourself".
        let request: StartSessionRequest = serde_json::from_str(
            r#"{"target_amount":2000000,"target_date":"2027-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(request.mode, DemoMode::Manual);
        assert!(request.bot_ids.is_empty());
    }

    #[test]
    fn starting_a_run_resets_the_book_unless_told_otherwise() {
        // A new target measured against an old run's positions would report
        // progress that has nothing to do with the new plan.
        let request: StartSessionRequest = serde_json::from_str(
            r#"{"target_amount":2000000,"target_date":"2027-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert!(request.reset_book);

        let kept: StartSessionRequest = serde_json::from_str(
            r#"{"target_amount":2000000,"target_date":"2027-01-01T00:00:00Z",
                "reset_book":false}"#,
        )
        .unwrap();
        assert!(!kept.reset_book);
    }

    #[test]
    fn a_mode_request_parses_the_names_a_client_sends() {
        let auto: ModeRequest = serde_json::from_str(r#"{"mode":"auto"}"#).unwrap();
        assert!(auto.mode.is_auto());
        assert!(auto.bot_ids.is_none());

        let manual: ModeRequest =
            serde_json::from_str(r#"{"mode":"manual","bot_ids":["a"]}"#).unwrap();
        assert!(!manual.mode.is_auto());
        assert_eq!(manual.bot_ids, Some(vec!["a".to_string()]));
    }
}
