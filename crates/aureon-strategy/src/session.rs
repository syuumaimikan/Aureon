//! A demo trading run: what the user is aiming at, and who is doing the trading.
//!
//! # Why a session exists rather than just a goal
//!
//! "Turn the bot on" and "here is my target" are the same decision from the
//! user's side — they sit down, say what they want and how they want to get
//! there, and expect both to still be true tomorrow. Splitting them into a
//! goal record and a mode flag stored somewhere else invites the two to
//! disagree, and a bot trading toward a target that has since changed is
//! worse than one with no target at all.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// Who places the orders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DemoMode {
    /// The user trades. Bots may still be evaluated, but nothing fills
    /// without a click.
    #[default]
    Manual,
    /// The bot trades, on its own schedule, without asking.
    Auto,
}

impl DemoMode {
    pub fn is_auto(self) -> bool {
        matches!(self, Self::Auto)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Auto => "auto",
        }
    }
}

impl std::str::FromStr for DemoMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_lowercase().as_str() {
            "manual" => Ok(Self::Manual),
            "auto" | "automatic" | "bot" => Ok(Self::Auto),
            other => Err(format!("'{other}' is not a demo mode")),
        }
    }
}

/// The smallest run worth setting a target over.
///
/// A one-day target on a demo account is not a plan, it is a coin flip, and
/// reporting "on track" or "behind" against it would be noise dressed as
/// guidance.
pub const MIN_HORIZON_DAYS: i64 = 7;

/// Beyond this, a target date stops being a plan and starts being a wish.
pub const MAX_HORIZON_DAYS: i64 = 365 * 30;

/// What the user set up when they entered the demo scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DemoSession {
    /// What they want the book to be worth.
    pub target_amount: f64,
    /// By when.
    pub target_date: DateTime<Utc>,
    pub mode: DemoMode,
    /// The balance the run started from, so progress is measured against
    /// where they actually began rather than against whatever the book
    /// happens to hold now.
    pub starting_equity: f64,
    pub started_at: DateTime<Utc>,
    /// Bots the auto mode is allowed to run. Empty means auto mode has
    /// nothing to do — reported rather than silently idling.
    #[serde(default)]
    pub bot_ids: Vec<String>,
    /// Instruments the built-in AI trades, when it is one of the runners.
    ///
    /// Stored here rather than read from the watchlist: a watchlist is a list
    /// of things to look at, and this is a list of things to trade against a
    /// target. Conflating them would mean adding a symbol to a watchlist
    /// quietly enrolled it for trading.
    #[serde(default)]
    pub ai_symbols: Vec<AiSymbol>,
    /// How realistically orders fill. See [`crate::execution`].
    #[serde(default)]
    pub execution: crate::execution::ExecutionMode,
    /// How long a realistic order waits, in seconds.
    #[serde(default = "default_latency")]
    pub execution_latency_seconds: i64,
}

fn default_latency() -> i64 {
    crate::execution::DEFAULT_LATENCY_SECONDS
}

/// One instrument the built-in AI is allowed to trade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSymbol {
    pub symbol: String,
    #[serde(default = "default_asset_class")]
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
}

fn default_asset_class() -> String {
    "stock".to_string()
}

/// How a run is going.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DemoProgress {
    pub target_amount: f64,
    pub current_equity: f64,
    pub starting_equity: f64,
    /// Fraction of the way from the start to the target, clamped to 0..=1.
    ///
    /// Clamped because a progress bar past 100% or below 0% reads as a
    /// rendering fault; the raw figures are all present for anyone who wants
    /// the real number.
    pub progress: f64,
    /// Gain still needed, as a fraction of current equity. Negative once met.
    pub remaining_return: f64,
    pub days_remaining: i64,
    pub days_elapsed: i64,
    /// The compound daily return that would reach the target from here.
    ///
    /// `None` once the target is met, or when the deadline has passed —
    /// there is no rate that reaches a target in zero days, and reporting a
    /// huge number would suggest one exists.
    pub required_daily_return: Option<f64>,
    /// Whether the run is ahead of a straight line from start to target.
    pub on_track: bool,
    pub met: bool,
    pub expired: bool,
}

impl DemoSession {
    pub fn new(
        target_amount: f64,
        target_date: DateTime<Utc>,
        starting_equity: f64,
    ) -> Result<Self, String> {
        Self::validate(target_amount, target_date, starting_equity, Utc::now())?;
        Ok(Self {
            target_amount,
            target_date,
            mode: DemoMode::Manual,
            starting_equity,
            started_at: Utc::now(),
            bot_ids: Vec::new(),
            ai_symbols: Vec::new(),
            execution: crate::execution::ExecutionMode::default(),
            execution_latency_seconds: default_latency(),
        })
    }

    /// Reject a target that cannot mean anything, with the reason.
    ///
    /// Refused rather than clamped: silently moving somebody's date is worse
    /// than telling them the one they picked will not work.
    pub fn validate(
        target_amount: f64,
        target_date: DateTime<Utc>,
        starting_equity: f64,
        now: DateTime<Utc>,
    ) -> Result<(), String> {
        if !target_amount.is_finite() || target_amount <= 0.0 {
            return Err("a target amount must be a positive number".to_string());
        }
        if target_amount <= starting_equity {
            return Err(
                "the target is at or below the starting balance, so it is already met".to_string(),
            );
        }

        let days = (target_date - now).num_days();
        if days < MIN_HORIZON_DAYS {
            return Err(format!(
                "a target needs at least {MIN_HORIZON_DAYS} days; anything shorter is a \
                 coin flip rather than a plan"
            ));
        }
        if days > MAX_HORIZON_DAYS {
            return Err("a target more than 30 years out is not a plan".to_string());
        }
        Ok(())
    }

    pub fn progress_at(&self, current_equity: f64, now: DateTime<Utc>) -> DemoProgress {
        let span = self.target_amount - self.starting_equity;
        let gained = current_equity - self.starting_equity;

        let progress = if span > 0.0 {
            (gained / span).clamp(0.0, 1.0)
        } else {
            // Guarded rather than assumed away: `validate` rejects this, but a
            // session loaded from an older row might still carry it, and a
            // division by zero here would render as NaN on screen.
            0.0
        };

        // Exact, not `num_days()`. Truncating loses the partial day, so a
        // target set 365 days out is answered with a rate that only reaches
        // it in 364 -- a small error, but one that compounds into a visibly
        // wrong figure by the deadline.
        let days_remaining_exact = (self.target_date - now).num_seconds() as f64 / 86_400.0;
        // A partial day left is still a day you have, so this rounds up.
        let days_remaining = days_remaining_exact.ceil() as i64;
        let days_elapsed = (now - self.started_at).num_days();
        let expired = days_remaining_exact <= 0.0;
        let met = current_equity >= self.target_amount;

        let required_daily_return = if met || expired || current_equity <= 0.0 {
            None
        } else {
            let ratio = self.target_amount / current_equity;
            Some(ratio.powf(1.0 / days_remaining_exact) - 1.0)
        };

        // A straight line from start to target over the run's full length.
        // Not a claim about how returns compound — just a reference the user
        // can read at a glance.
        let total_days = (self.target_date - self.started_at).num_days().max(1);
        let expected = self.starting_equity
            + span * (days_elapsed.clamp(0, total_days) as f64 / total_days as f64);

        DemoProgress {
            target_amount: self.target_amount,
            current_equity,
            starting_equity: self.starting_equity,
            progress,
            remaining_return: if current_equity > 0.0 {
                (self.target_amount - current_equity) / current_equity
            } else {
                f64::INFINITY
            },
            days_remaining: days_remaining.max(0),
            days_elapsed: days_elapsed.max(0),
            required_daily_return,
            on_track: current_equity >= expected,
            met,
            expired,
        }
    }

    pub fn progress(&self, current_equity: f64) -> DemoProgress {
        self.progress_at(current_equity, Utc::now())
    }
}

/// A sensible default target date for the setup form: one year out.
pub fn default_target_date() -> DateTime<Utc> {
    Utc::now() + Duration::days(365)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(target: f64, days: i64) -> DemoSession {
        DemoSession {
            target_amount: target,
            target_date: Utc::now() + Duration::days(days),
            mode: DemoMode::Manual,
            starting_equity: 1_000_000.0,
            started_at: Utc::now(),
            bot_ids: Vec::new(),
            ai_symbols: Vec::new(),
            execution: crate::execution::ExecutionMode::default(),
            execution_latency_seconds: default_latency(),
        }
    }

    #[test]
    fn a_target_below_the_starting_balance_is_refused_with_the_reason() {
        // Accepting it would show a run that starts complete.
        let error = DemoSession::validate(
            900_000.0,
            Utc::now() + Duration::days(365),
            1_000_000.0,
            Utc::now(),
        )
        .unwrap_err();
        assert!(error.contains("already met"), "{error}");
    }

    #[test]
    fn a_target_a_few_days_out_is_refused_rather_than_stretched() {
        // Silently moving somebody's date is worse than saying it will not
        // work: they would plan against a date they never chose.
        let error = DemoSession::validate(
            2_000_000.0,
            Utc::now() + Duration::days(2),
            1_000_000.0,
            Utc::now(),
        )
        .unwrap_err();
        assert!(error.contains("coin flip"), "{error}");
    }

    #[test]
    fn a_target_thirty_one_years_out_is_refused() {
        assert!(DemoSession::validate(
            2_000_000.0,
            Utc::now() + Duration::days(365 * 31),
            1_000_000.0,
            Utc::now(),
        )
        .is_err());
    }

    #[test]
    fn a_negative_or_nan_target_is_refused() {
        for bad in [-1.0, 0.0, f64::NAN, f64::INFINITY] {
            assert!(
                DemoSession::validate(bad, Utc::now() + Duration::days(365), 1_000.0, Utc::now())
                    .is_err(),
                "{bad} was accepted"
            );
        }
    }

    #[test]
    fn progress_is_measured_from_where_the_run_started() {
        // Not from the current balance, which would make progress reset every
        // time the user looked at it.
        let session = session(2_000_000.0, 365);
        let halfway = session.progress(1_500_000.0);
        assert!(
            (halfway.progress - 0.5).abs() < 1e-9,
            "{}",
            halfway.progress
        );
    }

    #[test]
    fn progress_does_not_run_past_the_end_of_the_bar() {
        // Over 100% reads as a rendering fault. The raw equity is still there
        // for anyone who wants the real number.
        let session = session(2_000_000.0, 365);
        let overshoot = session.progress(5_000_000.0);
        assert_eq!(overshoot.progress, 1.0);
        assert!(overshoot.met);
        assert_eq!(overshoot.current_equity, 5_000_000.0);

        let underwater = session.progress(500_000.0);
        assert_eq!(underwater.progress, 0.0);
        assert!(!underwater.met);
    }

    #[test]
    fn a_met_target_asks_for_no_further_daily_return() {
        // A rate to reach something already reached is not a number that
        // means anything.
        let session = session(2_000_000.0, 365);
        assert_eq!(session.progress(2_000_000.0).required_daily_return, None);
    }

    #[test]
    fn an_expired_target_asks_for_no_daily_return_rather_than_an_enormous_one() {
        // No rate reaches a target in zero days; reporting one would suggest
        // the run is still winnable.
        let session = session(2_000_000.0, -1);
        let progress = session.progress(1_200_000.0);
        assert!(progress.expired);
        assert_eq!(progress.required_daily_return, None);
        assert_eq!(progress.days_remaining, 0);
    }

    #[test]
    fn the_required_daily_return_compounds_to_the_target() {
        // A fixed `now`, so the day count is exactly 365 rather than 365
        // minus however long the test took to reach this line.
        let now = Utc::now();
        let mut session = session(2_000_000.0, 365);
        session.started_at = now;
        session.target_date = now + Duration::days(365);

        let rate = session
            .progress_at(1_000_000.0, now)
            .required_daily_return
            .unwrap();
        let compounded = 1_000_000.0 * (1.0 + rate).powi(365);

        assert!(
            (compounded - 2_000_000.0).abs() < 1.0,
            "compounded to {compounded}"
        );
    }

    #[test]
    fn a_partial_day_still_counts_as_a_day_remaining() {
        // Truncating would say zero days left at 23:59 on the day before the
        // deadline, and mark a live run expired.
        let now = Utc::now();
        let mut session = session(2_000_000.0, 1);
        session.target_date = now + Duration::hours(12);

        let progress = session.progress_at(1_000_000.0, now);
        assert_eq!(progress.days_remaining, 1);
        assert!(!progress.expired);
        assert!(progress.required_daily_return.is_some());
    }

    #[test]
    fn on_track_compares_against_the_straight_line_not_the_target() {
        // A run one day in is not "behind" for failing to have finished.
        let mut session = session(2_000_000.0, 365);
        session.started_at = Utc::now() - Duration::days(1);
        assert!(session.progress(1_010_000.0).on_track);
    }

    #[test]
    fn a_zero_width_target_does_not_produce_nan() {
        // `validate` rejects this, but a row stored by an older build might
        // still carry it, and NaN would render as a blank progress bar.
        let mut session = session(1_000_000.0, 365);
        session.target_amount = 1_000_000.0;
        let progress = session.progress(1_000_000.0);
        assert!(progress.progress.is_finite());
        assert_eq!(progress.progress, 0.0);
    }

    #[test]
    fn a_mode_round_trips_through_its_name() {
        for mode in [DemoMode::Manual, DemoMode::Auto] {
            assert_eq!(mode.as_str().parse::<DemoMode>(), Ok(mode));
        }
        assert_eq!("bot".parse::<DemoMode>(), Ok(DemoMode::Auto));
        assert!("sometimes".parse::<DemoMode>().is_err());
    }

    #[test]
    fn manual_is_the_default_mode() {
        // A session that arrives without a mode must not start trading by
        // itself. The safe reading of missing data is "do nothing".
        let restored: DemoSession = serde_json::from_str(
            r#"{"target_amount":2000000,"target_date":"2027-01-01T00:00:00Z",
                "mode":"manual","starting_equity":1000000,
                "started_at":"2026-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(restored.mode, DemoMode::Manual);
        assert_eq!(DemoMode::default(), DemoMode::Manual);
        assert!(restored.bot_ids.is_empty());
    }
}
