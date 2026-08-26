//! Rule-based trading strategies.
//!
//! A strategy is plain data — a list of `when this, do that` rules plus a set
//! of guards — which means one structure serves as the bot definition, the
//! shareable plugin format, and the document a visual builder edits. There is
//! no compiled form that could drift from what the user was shown.
//!
//! ```
//! use aureon_strategy::{presets, StrategyEngine};
//!
//! let strategy = presets::momentum_breakout();
//! assert!(strategy.is_valid());
//! assert!(strategy.guards.respect_risk_engine);
//! ```
//!
//! # Guards outrank rules
//!
//! [`engine`] runs protective guards *before* any rule and limiting guards
//! *after* whichever rule matched. A rule can therefore never enlarge a
//! position past the account's ceiling, trade a closed market, or keep trading
//! after the daily loss limit — however it is written, and whoever wrote it.
//! That matters most for strategies a user downloaded rather than authored.

pub mod engine;
pub mod execution;
pub mod goal;
pub mod indicator;
pub mod plugin;
pub mod presets;
pub mod rules;
pub mod session;
pub mod store;

pub use engine::{
    AiSnapshot, Blocker, EvaluationContext, OrderIntent, PositionSnapshot, StrategyDecision,
    StrategyEngine,
};
pub use goal::{
    Feasibility, FinancialGoal, GoalAssessment, GoalPlanner, MAX_POSITION_FRACTION,
    MAX_RISK_FRACTION_PER_TRADE,
};
pub use indicator::Indicator;
pub use plugin::{
    installed_id, plugin_of, Capabilities, InstallPlan, InstalledPlugin, PluginManifest,
    PluginReview, PLUGIN_FORMAT_VERSION,
};
pub use rules::{
    Action, Condition, CrossDirection, Rule, Sizing, Strategy, StrategyGuards, StrategyInstrument,
    StrategyIssue,
};
pub use session::{
    default_target_date, DemoMode, DemoProgress, DemoSession, MAX_HORIZON_DAYS, MIN_HORIZON_DAYS,
};
pub use store::{InMemoryStrategyStore, StoreError, StrategyStore};

pub fn strategy_subsystem_ready() -> bool {
    true
}
