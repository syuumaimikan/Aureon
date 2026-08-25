//! Goal-driven automated investing.
//!
//! The user names a target amount and a date; this works out what that would
//! take and whether it is reachable without ruining them.
//!
//! # Why this module refuses things
//!
//! A system told to reach a number by a date has an obvious failure mode: if
//! the target is out of reach, the only way to "try harder" is to take more
//! risk, and there is no upper bound on how much more. A goal of doubling in
//! six months does not become achievable by leveraging up — it becomes a
//! faster way to lose the account.
//!
//! So the required return is computed first and *classified*, and the risk
//! budget is derived from that classification while never exceeding a hard
//! ceiling. When a goal needs more than the ceiling allows, the assessment
//! says the goal is not reachable safely and the plan targets the best
//! outcome the ceiling permits instead. It never silently gambles.
//!
//! [`MAX_RISK_FRACTION_PER_TRADE`] and [`MAX_POSITION_FRACTION`] are the
//! ceilings, and nothing in this module can raise them.

use aureon_core::Timeframe;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    indicator::Indicator,
    rules::{
        Action, Condition, Rule, Sizing, Strategy, StrategyGuards, StrategyInstrument,
    },
};

/// The most of the account that may be risked on one trade, ever.
///
/// At 2%, fifteen consecutive losses cost about a quarter of the account —
/// survivable. There is no goal urgent enough to justify raising this.
pub const MAX_RISK_FRACTION_PER_TRADE: f64 = 0.02;

/// The most of the account one position may become, ever.
pub const MAX_POSITION_FRACTION: f64 = 0.30;

/// Annualized return above which a goal is treated as ambitious.
///
/// Long-run broad equity returns sit near 7–10% a year. Twelve percent is
/// already better than most professionals manage consistently.
const AMBITIOUS_THRESHOLD: f64 = 0.12;

/// Annualized return above which a goal is treated as unreachable safely.
///
/// Sustained 30% a year is the territory of the best track records in history.
/// Planning around it as though it were routine is how accounts are lost.
const UNREALISTIC_THRESHOLD: f64 = 0.30;

/// What the user is trying to achieve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinancialGoal {
    pub id: String,
    pub name: String,
    /// The amount they want the account to be worth.
    pub target_amount: f64,
    /// When they want it by.
    pub deadline: DateTime<Utc>,
    /// Money they intend to add each month, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_contribution: Option<f64>,
    /// Instruments the plan may trade.
    pub instruments: Vec<StrategyInstrument>,
    #[serde(default = "default_timeframe")]
    pub timeframe: Timeframe,
}

fn default_timeframe() -> Timeframe {
    Timeframe::D1
}

/// How reachable a goal is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feasibility {
    /// The account is already worth the target.
    AlreadyMet,
    /// The deadline has passed.
    Expired,
    /// The required return is modest.
    Comfortable,
    /// Achievable, but it needs better-than-average performance.
    Ambitious,
    /// Reaching it would require risk this system will not take.
    Unrealistic,
}

impl Feasibility {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AlreadyMet => "already_met",
            Self::Expired => "expired",
            Self::Comfortable => "comfortable",
            Self::Ambitious => "ambitious",
            Self::Unrealistic => "unrealistic",
        }
    }

    /// Whether a plan built for this goal is allowed to trade at all.
    pub fn should_trade(&self) -> bool {
        matches!(self, Self::Comfortable | Self::Ambitious)
    }
}

/// What the goal would take, and what the plan is allowed to do about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalAssessment {
    pub goal_id: String,
    pub assessed_at: DateTime<Utc>,
    pub current_value: f64,
    pub target_amount: f64,
    /// Negative when the account is already past the target.
    pub shortfall: f64,
    pub days_remaining: i64,
    pub years_remaining: f64,

    /// Total return needed over the whole horizon, as a fraction.
    pub required_total_return: f64,
    /// The same, annualized.
    pub required_annualized_return: f64,
    /// Required return once planned contributions are counted. Lower than the
    /// figure above, because deposits do part of the work.
    pub required_annualized_return_with_contributions: f64,
    pub total_planned_contributions: f64,

    pub feasibility: Feasibility,
    /// Risk per trade the plan will use — never above the ceiling.
    pub risk_fraction_per_trade: f64,
    /// Position ceiling the plan will use.
    pub max_position_fraction: f64,
    /// True when the goal needed more than the ceiling allows.
    pub capped_by_risk_limits: bool,

    pub summary_en: String,
    pub summary_ja: String,
    pub notes_en: Vec<String>,
    pub notes_ja: Vec<String>,
}

pub struct GoalPlanner;

impl GoalPlanner {
    /// Work out what `goal` would require of an account worth `current_value`.
    pub fn assess(goal: &FinancialGoal, current_value: f64, now: DateTime<Utc>) -> GoalAssessment {
        let days_remaining = (goal.deadline - now).num_days();
        let years_remaining = (days_remaining as f64 / 365.25).max(0.0);
        let shortfall = goal.target_amount - current_value;

        let months_remaining = (days_remaining as f64 / 30.44).max(0.0);
        let total_planned_contributions = goal
            .monthly_contribution
            .map(|amount| amount.max(0.0) * months_remaining)
            .unwrap_or(0.0);

        // Two required returns: one on the account alone, one crediting the
        // deposits. Showing both makes it obvious when saving more is the
        // easier lever than trading better — which it usually is.
        let required_total_return = if current_value > 0.0 {
            goal.target_amount / current_value - 1.0
        } else {
            f64::INFINITY
        };
        let required_annualized_return =
            annualize(current_value, goal.target_amount, years_remaining);
        let required_annualized_return_with_contributions = annualize(
            current_value + total_planned_contributions,
            goal.target_amount,
            years_remaining,
        );

        // Contributions count: a goal that deposits get you to is not an
        // aggressive goal, whatever the headline number says.
        let effective_required = required_annualized_return_with_contributions;

        let feasibility = if shortfall <= 0.0 {
            Feasibility::AlreadyMet
        } else if days_remaining <= 0 {
            Feasibility::Expired
        } else if !effective_required.is_finite() {
            Feasibility::Unrealistic
        } else if effective_required <= AMBITIOUS_THRESHOLD {
            Feasibility::Comfortable
        } else if effective_required <= UNREALISTIC_THRESHOLD {
            Feasibility::Ambitious
        } else {
            Feasibility::Unrealistic
        };

        // Risk scales with ambition, then meets a ceiling it cannot pass.
        let uncapped_risk: f64 = match feasibility {
            Feasibility::AlreadyMet | Feasibility::Expired => 0.0,
            Feasibility::Comfortable => 0.005,
            Feasibility::Ambitious => 0.01,
            // Deliberately *not* higher than Ambitious. An out-of-reach goal
            // does not earn a bigger bet; it earns being told the truth.
            Feasibility::Unrealistic => 0.01,
        };
        let risk_fraction_per_trade = uncapped_risk.min(MAX_RISK_FRACTION_PER_TRADE);

        let max_position_fraction: f64 = match feasibility {
            Feasibility::AlreadyMet | Feasibility::Expired => 0.0,
            Feasibility::Comfortable => 0.15,
            Feasibility::Ambitious | Feasibility::Unrealistic => 0.25,
        };
        let max_position_fraction = max_position_fraction.min(MAX_POSITION_FRACTION);

        let capped_by_risk_limits = matches!(feasibility, Feasibility::Unrealistic);

        let (summary_en, summary_ja, notes_en, notes_ja) = describe(
            goal,
            feasibility,
            current_value,
            years_remaining,
            days_remaining,
            required_annualized_return,
            effective_required,
            total_planned_contributions,
        );

        GoalAssessment {
            goal_id: goal.id.clone(),
            assessed_at: now,
            current_value,
            target_amount: goal.target_amount,
            shortfall,
            days_remaining,
            years_remaining,
            required_total_return,
            required_annualized_return,
            required_annualized_return_with_contributions:
                required_annualized_return_with_contributions,
            total_planned_contributions,
            feasibility,
            risk_fraction_per_trade,
            max_position_fraction,
            capped_by_risk_limits,
            summary_en,
            summary_ja,
            notes_en,
            notes_ja,
        }
    }

    /// Build the strategy that pursues `goal`.
    ///
    /// The generated strategy is an ordinary [`Strategy`], so it runs through
    /// the same engine, guards, and risk gate as one a user wrote by hand. It
    /// gets no privileged path.
    ///
    /// It is returned **disabled** when the goal is met, expired, or out of
    /// reach — the caller must not have to remember to check.
    pub fn plan(goal: &FinancialGoal, assessment: &GoalAssessment) -> Strategy {
        let stop_loss = 0.07;

        let guards = StrategyGuards {
            max_position_fraction: assessment.max_position_fraction.min(MAX_POSITION_FRACTION),
            stop_loss_pct: Some(stop_loss),
            // Take profit scales with how much ground there is to make up, but
            // stays within a range a real move can reach.
            take_profit_pct: Some(match assessment.feasibility {
                Feasibility::Comfortable => 0.12,
                _ => 0.18,
            }),
            max_trades_per_day: Some(3),
            max_daily_loss_fraction: Some(0.03),
            respect_risk_engine: true,
            only_when_market_open: true,
        };

        let rules = vec![
            Rule {
                name: "Protect gains".to_string(),
                description: "Step aside when the model turns against the position.".to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::HasPosition,
                        Condition::AiExpectedReturnAtMost { threshold: -0.005 },
                    ],
                },
                action: Action::Sell {
                    sizing: Sizing::EntirePosition,
                },
                enabled: true,
            },
            Rule {
                name: "Exit a broken trend".to_string(),
                description: "Close if price loses its 50-bar average.".to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::HasPosition,
                        Condition::IsBelow {
                            left: Indicator::Close,
                            right: Indicator::Sma { period: 50 },
                        },
                    ],
                },
                action: Action::Sell {
                    sizing: Sizing::EntirePosition,
                },
                enabled: true,
            },
            Rule {
                name: "Enter with the trend".to_string(),
                description: "Buy when the model is confident and the trend agrees, sized so \
                              a stop costs only the budgeted risk."
                    .to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::NoPosition,
                        Condition::RiskAllowsTrade,
                        Condition::AiConfidenceAtLeast {
                            // A harder goal does not lower the bar for entry.
                            threshold: 0.55,
                        },
                        Condition::AiExpectedReturnAtLeast { threshold: 0.005 },
                        Condition::IsAbove {
                            left: Indicator::Close,
                            right: Indicator::Sma { period: 50 },
                        },
                    ],
                },
                action: Action::Buy {
                    sizing: Sizing::RiskFraction {
                        risk_fraction: assessment
                            .risk_fraction_per_trade
                            .min(MAX_RISK_FRACTION_PER_TRADE),
                        stop_loss_pct: stop_loss,
                    },
                },
                enabled: true,
            },
        ];

        Strategy {
            id: format!("goal-{}", goal.id),
            name: format!("Goal plan — {}", goal.name),
            description: assessment.summary_en.clone(),
            author: "Aureon".to_string(),
            version: "1".to_string(),
            instruments: goal.instruments.clone(),
            timeframe: goal.timeframe,
            rules,
            guards,
            // Only a goal that is actually being pursued may trade.
            enabled: assessment.feasibility.should_trade() && !goal.instruments.is_empty(),
        }
    }
}

/// Annualized return needed to get from `from` to `to` in `years`.
fn annualize(from: f64, to: f64, years: f64) -> f64 {
    if from <= 0.0 || to <= 0.0 {
        return f64::INFINITY;
    }
    if to <= from {
        return 0.0;
    }
    if years <= 0.0 {
        return f64::INFINITY;
    }
    (to / from).powf(1.0 / years) - 1.0
}

#[allow(clippy::too_many_arguments)]
fn describe(
    goal: &FinancialGoal,
    feasibility: Feasibility,
    current_value: f64,
    years: f64,
    days: i64,
    required_annualized: f64,
    effective_required: f64,
    contributions: f64,
) -> (String, String, Vec<String>, Vec<String>) {
    // Past a certain point a percentage stops informing anyone. "2,000% a
    // year" and "155,000,000% a year" are both just "no", and printing the
    // second one reads as a bug rather than an answer.
    // Past a certain point a percentage stops informing anyone. "2,000% a year"
    // and "155,000,000% a year" are both just "no", and printing the second one
    // reads as a bug rather than an answer.
    let percent = |value: f64| {
        if !value.is_finite() || value > 10.0 {
            "an impossible return".to_string()
        } else if value >= 1.0 {
            format!("about {:.0}% a year", value * 100.0)
        } else {
            format!("about {:.1}% a year", value * 100.0)
        }
    };
    let percent_ja = |value: f64| {
        if !value.is_finite() || value > 10.0 {
            "実現不可能な利回り".to_string()
        } else if value >= 1.0 {
            format!("年率約{:.0}%", value * 100.0)
        } else {
            format!("年率約{:.1}%", value * 100.0)
        }
    };

    let mut notes_en = Vec::new();
    let mut notes_ja = Vec::new();

    let (summary_en, summary_ja) = match feasibility {
        Feasibility::AlreadyMet => (
            format!(
                "Already there: the account is worth {current_value:.0} against a target of {:.0}.",
                goal.target_amount
            ),
            format!(
                "目標達成済みです。現在の資産{current_value:.0}に対し、目標は{:.0}です。",
                goal.target_amount
            ),
        ),
        Feasibility::Expired => (
            "The deadline for this goal has passed.".to_string(),
            "この目標の期限は過ぎています。".to_string(),
        ),
        Feasibility::Comfortable => (
            format!(
                "Reaching {:.0} in {days} days needs {} — within the range a diversified \
                 portfolio has historically delivered.",
                goal.target_amount,
                percent(effective_required)
            ),
            format!(
                "{days}日で{:.0}に到達するには{}が必要です。分散されたポートフォリオが\
                 歴史的に達成してきた範囲内です。",
                goal.target_amount,
                percent_ja(effective_required)
            ),
        ),
        Feasibility::Ambitious => (
            format!(
                "Reaching {:.0} in {days} days needs {}. That is achievable but well above \
                 average, and it is not something to count on.",
                goal.target_amount,
                percent(effective_required)
            ),
            format!(
                "{days}日で{:.0}に到達するには{}が必要です。達成は可能ですが平均を大きく\
                 上回る水準であり、当てにできる前提ではありません。",
                goal.target_amount,
                percent_ja(effective_required)
            ),
        ),
        Feasibility::Unrealistic => (
            format!(
                "Reaching {:.0} in {days} days would need {}. Aureon will not take the \
                 risk that would require, so this plan aims for the best outcome its \
                 limits allow instead.",
                goal.target_amount,
                percent(effective_required)
            ),
            format!(
                "{days}日で{:.0}に到達するには{}が必要です。Aureonはそれに必要なリスクを\
                 取りません。この計画は安全な範囲で最善の結果を目指します。",
                goal.target_amount,
                percent_ja(effective_required)
            ),
        ),
    };

    if years > 0.0 && matches!(
        feasibility,
        Feasibility::Comfortable | Feasibility::Ambitious | Feasibility::Unrealistic
    ) {
        if contributions > 0.0 {
            notes_en.push(format!(
                "Planned deposits of {contributions:.0} cut the required return from {} to {}.",
                percent(required_annualized),
                percent(effective_required)
            ));
            notes_ja.push(format!(
                "予定している積立{contributions:.0}により、必要な利回りは{}から{}に下がります。",
                percent_ja(required_annualized),
                percent_ja(effective_required)
            ));
        } else {
            notes_en.push(
                "Adding regular deposits would lower the return this goal needs — usually the \
                 easier lever than trading better."
                    .to_string(),
            );
            notes_ja.push(
                "定期的な積立を加えると必要な利回りが下がります。多くの場合、運用成績を上げるより\
                 確実な手段です。"
                    .to_string(),
            );
        }
    }

    if matches!(feasibility, Feasibility::Unrealistic) {
        notes_en.push(format!(
            "Risk stays capped at {:.1}% of the account per trade and {:.0}% in any one \
             position. A goal being urgent does not make larger bets safer.",
            MAX_RISK_FRACTION_PER_TRADE * 100.0,
            MAX_POSITION_FRACTION * 100.0
        ));
        notes_ja.push(format!(
            "リスクは1回の取引あたり資産の{:.1}%、1銘柄あたり{:.0}%に制限されます。\
             目標が切迫していても、大きく賭けることが安全になるわけではありません。",
            MAX_RISK_FRACTION_PER_TRADE * 100.0,
            MAX_POSITION_FRACTION * 100.0
        ));
        notes_en.push(
            "Consider a later deadline, a smaller target, or larger deposits.".to_string(),
        );
        notes_ja.push("期限を延ばす、目標額を下げる、積立を増やすことを検討してください。".to_string());
    }

    notes_en.push(
        "This is an estimate from historical behaviour, not a prediction. Markets can lose \
         you money."
            .to_string(),
    );
    notes_ja.push(
        "これは過去の値動きにもとづく試算であり、将来を保証するものではありません。損失が生じる\
         可能性があります。"
            .to_string(),
    );

    (summary_en, summary_ja, notes_en, notes_ja)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn goal(target: f64, days: i64) -> FinancialGoal {
        FinancialGoal {
            id: "g1".to_string(),
            name: "Test goal".to_string(),
            target_amount: target,
            deadline: Utc::now() + Duration::days(days),
            monthly_contribution: None,
            instruments: vec![StrategyInstrument {
                symbol: "AAPL".to_string(),
                asset_class: "stock".to_string(),
                exchange: Some("NASDAQ".to_string()),
            }],
            timeframe: Timeframe::D1,
        }
    }

    #[test]
    fn a_modest_goal_is_comfortable() {
        // 10% over three years is about 3.2% a year.
        let assessment = GoalPlanner::assess(&goal(11_000.0, 365 * 3), 10_000.0, Utc::now());
        assert_eq!(assessment.feasibility, Feasibility::Comfortable);
        assert!(assessment.required_annualized_return < 0.05);
    }

    #[test]
    fn a_stretch_goal_is_ambitious() {
        // Doubling in four years is about 19% a year.
        let assessment = GoalPlanner::assess(&goal(20_000.0, 365 * 4), 10_000.0, Utc::now());
        assert_eq!(assessment.feasibility, Feasibility::Ambitious);
    }

    #[test]
    fn doubling_in_six_months_is_unrealistic() {
        let assessment = GoalPlanner::assess(&goal(20_000.0, 180), 10_000.0, Utc::now());
        assert_eq!(assessment.feasibility, Feasibility::Unrealistic);
        assert!(assessment.capped_by_risk_limits);
    }

    #[test]
    fn an_unrealistic_goal_does_not_get_a_bigger_risk_budget() {
        // The whole safety argument: ambition must not buy leverage.
        let ambitious = GoalPlanner::assess(&goal(20_000.0, 365 * 4), 10_000.0, Utc::now());
        let absurd = GoalPlanner::assess(&goal(1_000_000.0, 90), 10_000.0, Utc::now());

        assert!(
            absurd.risk_fraction_per_trade <= ambitious.risk_fraction_per_trade,
            "an unreachable goal was given {} risk against {} for a reachable one",
            absurd.risk_fraction_per_trade,
            ambitious.risk_fraction_per_trade
        );
    }

    #[test]
    fn risk_never_exceeds_the_ceilings() {
        for (target, days) in [
            (11_000.0, 365 * 5),
            (50_000.0, 365),
            (10_000_000.0, 30),
            (f64::MAX, 1),
        ] {
            let assessment = GoalPlanner::assess(&goal(target, days), 10_000.0, Utc::now());
            assert!(
                assessment.risk_fraction_per_trade <= MAX_RISK_FRACTION_PER_TRADE,
                "risk {} exceeded the ceiling",
                assessment.risk_fraction_per_trade
            );
            assert!(
                assessment.max_position_fraction <= MAX_POSITION_FRACTION,
                "position {} exceeded the ceiling",
                assessment.max_position_fraction
            );
        }
    }

    #[test]
    fn a_met_goal_reports_as_met_and_stops_trading() {
        let target = goal(5_000.0, 365);
        let assessment = GoalPlanner::assess(&target, 10_000.0, Utc::now());
        assert_eq!(assessment.feasibility, Feasibility::AlreadyMet);
        assert!(assessment.shortfall < 0.0);
        assert_eq!(assessment.risk_fraction_per_trade, 0.0);

        let plan = GoalPlanner::plan(&target, &assessment);
        assert!(!plan.enabled, "a met goal must not keep trading");
    }

    #[test]
    fn an_expired_goal_stops_trading() {
        let target = goal(50_000.0, -10);
        let assessment = GoalPlanner::assess(&target, 10_000.0, Utc::now());
        assert_eq!(assessment.feasibility, Feasibility::Expired);

        let plan = GoalPlanner::plan(&target, &assessment);
        assert!(!plan.enabled);
    }

    #[test]
    fn an_unrealistic_goal_produces_a_disabled_plan() {
        // It still produces a plan so the UI can show what it *would* do, but
        // it does not run.
        let target = goal(1_000_000.0, 60);
        let assessment = GoalPlanner::assess(&target, 10_000.0, Utc::now());
        let plan = GoalPlanner::plan(&target, &assessment);

        assert!(!plan.enabled);
        assert!(plan.is_valid(), "{:#?}", plan.validate());
    }

    #[test]
    fn a_reachable_goal_produces_a_live_valid_plan() {
        let target = goal(13_000.0, 365 * 2);
        let assessment = GoalPlanner::assess(&target, 10_000.0, Utc::now());
        let plan = GoalPlanner::plan(&target, &assessment);

        assert!(plan.enabled);
        assert!(plan.is_valid(), "{:#?}", plan.validate());
        assert!(plan.guards.respect_risk_engine);
        assert!(plan.guards.stop_loss_pct.is_some());
    }

    #[test]
    fn contributions_lower_the_required_return() {
        let mut without = goal(30_000.0, 365 * 3);
        without.monthly_contribution = None;
        let mut with = without.clone();
        with.monthly_contribution = Some(400.0);

        let plain = GoalPlanner::assess(&without, 10_000.0, Utc::now());
        let saving = GoalPlanner::assess(&with, 10_000.0, Utc::now());

        assert!(
            saving.required_annualized_return_with_contributions
                < plain.required_annualized_return_with_contributions,
            "deposits should reduce the required return"
        );
        assert!(saving.total_planned_contributions > 14_000.0);
    }

    #[test]
    fn contributions_can_move_a_goal_into_reach() {
        let mut target = goal(40_000.0, 365 * 3);
        let unaided = GoalPlanner::assess(&target, 10_000.0, Utc::now());
        assert!(matches!(
            unaided.feasibility,
            Feasibility::Ambitious | Feasibility::Unrealistic
        ));

        target.monthly_contribution = Some(800.0);
        let aided = GoalPlanner::assess(&target, 10_000.0, Utc::now());
        assert_eq!(aided.feasibility, Feasibility::Comfortable);
    }

    #[test]
    fn a_plan_with_no_instruments_stays_disabled() {
        let mut target = goal(13_000.0, 365 * 2);
        target.instruments.clear();
        let assessment = GoalPlanner::assess(&target, 10_000.0, Utc::now());
        let plan = GoalPlanner::plan(&target, &assessment);

        assert!(!plan.enabled);
    }

    #[test]
    fn a_zero_balance_account_cannot_reach_a_positive_target() {
        let assessment = GoalPlanner::assess(&goal(10_000.0, 365), 0.0, Utc::now());
        assert_eq!(assessment.feasibility, Feasibility::Unrealistic);
        assert!(!assessment.required_annualized_return.is_finite());
    }

    #[test]
    fn every_assessment_is_explained_in_both_languages() {
        for (target, days, value) in [
            (11_000.0, 365 * 3, 10_000.0),
            (20_000.0, 365 * 4, 10_000.0),
            (1_000_000.0, 60, 10_000.0),
            (5_000.0, 365, 10_000.0),
            (50_000.0, -5, 10_000.0),
        ] {
            let assessment = GoalPlanner::assess(&goal(target, days), value, Utc::now());
            assert!(!assessment.summary_en.trim().is_empty());
            assert!(!assessment.summary_ja.trim().is_empty());
            assert_eq!(
                assessment.notes_en.len(),
                assessment.notes_ja.len(),
                "note counts differ for {:?}",
                assessment.feasibility
            );
        }
    }

    #[test]
    fn a_summary_never_repeats_a_unit() {
        // The percentage formatter supplies "about ... a year"; a sentence
        // that also carried them produced "about about 14.5% a year a year".
        for (target, days) in [(11_000.0, 365 * 3), (20_000.0, 365 * 4)] {
            let assessment = GoalPlanner::assess(&goal(target, days), 10_000.0, Utc::now());
            assert!(
                !assessment.summary_en.contains("about about"),
                "{}",
                assessment.summary_en
            );
            assert!(
                !assessment.summary_en.contains("a year a year"),
                "{}",
                assessment.summary_en
            );
        }
    }

    #[test]
    fn an_unrealistic_goal_says_so_in_its_summary() {
        let assessment = GoalPlanner::assess(&goal(1_000_000.0, 60), 10_000.0, Utc::now());
        assert!(
            assessment.summary_en.contains("will not take the"),
            "{}",
            assessment.summary_en
        );
        assert!(
            assessment.summary_en.contains("impossible return"),
            "an absurd required return should not be printed as a percentage: {}",
            assessment.summary_en
        );
        assert!(assessment
            .notes_en
            .iter()
            .any(|note| note.contains("later deadline")));
    }

    #[test]
    fn assessments_round_trip_through_json() {
        let assessment = GoalPlanner::assess(&goal(13_000.0, 365), 10_000.0, Utc::now());
        let json = serde_json::to_string(&assessment).unwrap();
        let restored: GoalAssessment = serde_json::from_str(&json).unwrap();
        assert_eq!(assessment.feasibility, restored.feasibility);
        assert_eq!(assessment.goal_id, restored.goal_id);
    }
}
