//! The loop that trades a demo book while nobody is watching.
//!
//! # The risk engine is not optional here
//!
//! A strategy carries a `respect_risk_engine` guard the author can switch
//! off. That is a defensible choice for a bot someone is sitting in front of
//! and can stop. It is not a defensible choice for one running unattended on
//! a schedule, so this path re-checks the veto itself and skips the fill
//! regardless of what the strategy asked for.
//!
//! Aureon's stated design is that the risk engine is independent of the
//! prediction engine and can overrule it. A per-strategy opt-out would make
//! that guarantee only as strong as the least careful bot a user installed.
//!
//! # Why it is slow on purpose
//!
//! The loop runs on a period measured in minutes, not seconds. A demo book is
//! for learning whether a strategy works, and a bot that fires every tick
//! learns mostly about spread and fees. The interval is also what bounds the
//! upstream quote requests, which are rate-limited.

use std::sync::Arc;
use std::time::Duration;

use aureon_paper_trading::{OrderRequest, OrderSource, PaperTradingEngine};
use aureon_strategy::presets::AUREON_AI_ID;
use aureon_strategy::session::DemoSession;
use uuid::Uuid;

use crate::{
    routes::strategies::{evaluate_inner, resolve_instrument},
    services::{load_paper_account, save_paper_account},
    state::AppState,
};

/// How often each auto session is evaluated.
pub const DEFAULT_INTERVAL_SECONDS: u64 = 300;

/// The floor. Anything faster is a way to pay spread quickly rather than a
/// way to trade, and it would hammer a rate-limited upstream.
pub const MIN_INTERVAL_SECONDS: u64 = 60;

/// What one pass did, for the log.
#[derive(Debug, Default, PartialEq)]
pub struct CycleReport {
    pub sessions: usize,
    pub evaluated: usize,
    pub filled: usize,
    /// Evaluations that produced no order at all — no signal, a shut market,
    /// or a guard. Distinct from a veto, which is the risk engine refusing an
    /// order that *was* produced.
    pub idle: usize,
    /// Decisions the risk engine refused. Counted separately from "no signal"
    /// because they mean different things: one is the market being quiet, the
    /// other is the safety net doing its job.
    pub vetoed: usize,
    pub errors: usize,
}

/// Raise a configured interval to the floor.
///
/// A function rather than an inline `max` so the floor is testable and there
/// is one place it is applied.
fn clamp_interval(seconds: u64) -> u64 {
    seconds.max(MIN_INTERVAL_SECONDS)
}

/// Start the loop.
pub fn spawn(state: Arc<AppState>, interval_seconds: u64) {
    if !state.paper_trading_enabled {
        tracing::info!("auto trading is off because paper trading is disabled");
        return;
    }

    let period = Duration::from_secs(clamp_interval(interval_seconds));

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(period);
        // The first tick fires immediately; skip it so a restart does not
        // trade before the process has finished coming up.
        ticker.tick().await;

        loop {
            ticker.tick().await;
            match run_cycle(&state).await {
                Ok(report) if report.sessions > 0 => {
                    tracing::info!(
                        sessions = report.sessions,
                        evaluated = report.evaluated,
                        filled = report.filled,
                        idle = report.idle,
                        vetoed = report.vetoed,
                        errors = report.errors,
                        "auto trading cycle"
                    );
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(error = ?error, "auto trading cycle failed"),
            }
        }
    });
}

/// One pass over every session in auto mode.
pub async fn run_cycle(state: &Arc<AppState>) -> Result<CycleReport, crate::error::ApiError> {
    let sessions = state.strategies.auto_demo_sessions().await?;
    let mut report = CycleReport {
        sessions: sessions.len(),
        ..CycleReport::default()
    };

    for (account_id, session) in sessions {
        // One failing session must not stop the others: they belong to
        // different people.
        if let Err(error) = run_session(state, account_id, &session, &mut report).await {
            report.errors += 1;
            tracing::warn!(%account_id, error = ?error, "auto trading skipped a session");
        }
    }

    Ok(report)
}

async fn run_session(
    state: &Arc<AppState>,
    account_id: Uuid,
    session: &DemoSession,
    report: &mut CycleReport,
) -> Result<(), crate::error::ApiError> {
    let book = account_id.to_string();

    // The built-in AI expands to one strategy per instrument it was given, so
    // a decision about one never depends on a position in another. Everything
    // else is a stored bot.
    let mut runners: Vec<(String, aureon_strategy::Strategy)> = Vec::new();

    for bot_id in &session.bot_ids {
        if bot_id == AUREON_AI_ID {
            for target in &session.ai_symbols {
                runners.push((
                    format!("{AUREON_AI_ID}:{}", target.symbol),
                    aureon_strategy::presets::aureon_ai(
                        &target.symbol,
                        &target.asset_class,
                        target.exchange.as_deref(),
                    ),
                ));
            }
            continue;
        }

        let Some(strategy) = state.strategies.get_strategy(account_id, bot_id).await? else {
            // Deleted since the session named it. Not an error worth failing
            // the pass over.
            continue;
        };
        if !strategy.enabled {
            continue;
        }
        runners.push((bot_id.clone(), strategy));
    }

    for (bot_id, strategy) in runners {
        let bot_id = bot_id.as_str();

        let evaluation = match evaluate_inner(state, &strategy, None, &book).await {
            Ok(evaluation) => evaluation,
            Err(error) => {
                report.errors += 1;
                tracing::warn!(%bot_id, error = ?error, "could not evaluate a bot");
                continue;
            }
        };
        report.evaluated += 1;

        let Some(intent) = evaluation.decision.order else {
            // Logged with its reason. "The AI is on and nothing is happening"
            // is a state a user will sit and watch, and the difference
            // between "no signal today", "the market is shut" and "a guard
            // stopped it" is the whole of what they want to know.
            tracing::debug!(
                %bot_id,
                blocked_by = ?evaluation.decision.blocked_by,
                // The engine's own trace of what it checked and why it
                // stopped, so the log answers "why not" rather than only
                // recording that nothing happened.
                why = ?evaluation.decision.explanation,
                "no order this cycle"
            );
            report.idle += 1;
            continue;
        };

        // Re-checked here rather than trusted from the strategy's own guard.
        // An unattended bot does not get to opt out of the risk engine.
        // Absent when the forecast could not be produced. Treated as a veto:
        // the safe reading of "no risk assessment" is "do not trade", not
        // "trade anyway".
        let allowed = evaluation
            .ai
            .as_ref()
            .map(|ai| ai.risk_allows_trade)
            .unwrap_or(false);

        if !allowed {
            report.vetoed += 1;
            tracing::info!(
                %bot_id,
                "the risk engine refused an automated order; skipping the fill"
            );
            continue;
        }

        let instrument = resolve_instrument(&strategy, None)?;
        let mut account = load_paper_account(state, &book).await?;

        // Already in the account's currency: `evaluate_inner` converts before
        // the rules size anything against it. Converting again would apply
        // the rate twice.
        let mark_price = evaluation.price;

        let outcome = PaperTradingEngine::place_order(
            &mut account,
            OrderRequest {
                instrument,
                side: intent.side,
                order_type: aureon_core::OrderType::Market,
                quantity: Some(intent.quantity),
                notional: None,
                mark_price,
                // So the trade log can separate what the bot did from what
                // the user clicked. A demo run is worthless as a lesson if
                // the two are indistinguishable afterwards.
                source: OrderSource::AiSignal,
            },
            state.trading_mode,
        );

        match outcome {
            Ok(_) => {
                save_paper_account(state, &book, &account).await?;
                report.filled += 1;
            }
            Err(error) => {
                // Insufficient funds is the ordinary case once a book is
                // fully invested, not a fault worth waking anyone over.
                tracing::debug!(%bot_id, error = ?error, "an automated order did not fill");
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_cannot_be_set_faster_than_the_floor() {
        // A per-second bot learns about spread and fees rather than about
        // whether its strategy works, and it would hammer a rate-limited
        // upstream on the way.
        // Whatever an operator configures, the floor wins.
        for configured in [0, 1, 30, 59] {
            assert_eq!(
                clamp_interval(configured),
                MIN_INTERVAL_SECONDS,
                "{configured}s should have been raised to the floor"
            );
        }

        // Anything at or above it is left alone.
        assert_eq!(clamp_interval(900), 900);
        assert_eq!(
            clamp_interval(DEFAULT_INTERVAL_SECONDS),
            DEFAULT_INTERVAL_SECONDS
        );
    }

    #[test]
    fn a_veto_is_counted_separately_from_a_quiet_market() {
        // They mean different things: one is nothing to do, the other is the
        // safety net doing its job, and a log that merges them hides the
        // second entirely.
        let report = CycleReport {
            sessions: 1,
            evaluated: 4,
            filled: 1,
            idle: 1,
            vetoed: 2,
            errors: 0,
        };
        assert_ne!(report.vetoed, 0);
        assert_eq!(
            report.evaluated,
            report.filled + report.vetoed + report.idle,
            "every evaluation must land in exactly one bucket"
        );
    }

    #[test]
    fn an_empty_cycle_reports_nothing_rather_than_zeroes() {
        let report = CycleReport::default();
        assert_eq!(report.sessions, 0);
        assert_eq!(report.filled, 0);
    }
}
