//! Evaluating a strategy against the current market state.
//!
//! The order of operations is the whole design:
//!
//! 1. **Protective guards run first.** A stop loss or a take profit fires
//!    before any rule is consulted, because a rule that says "buy the dip"
//!    must not be able to talk the account out of an exit it already committed
//!    to.
//! 2. **Rules are tried in order**, first match wins.
//! 3. **Limiting guards run last** and can shrink or refuse whatever the rule
//!    asked for.
//!
//! A rule can therefore never enlarge a position beyond the account's ceiling,
//! trade a shut market, or keep trading after the daily loss limit — no matter
//! how it is written.

use aureon_core::{SignalDirection, TradeSide};
use serde::{Deserialize, Serialize};

use crate::{
    indicator::Indicator,
    rules::{Action, Condition, CrossDirection, Rule, Sizing, Strategy},
};

/// What the AI currently thinks, flattened so this crate need not depend on
/// the prediction stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiSnapshot {
    pub signal: SignalDirection,
    pub confidence: f64,
    /// Expected return over the model's horizon, as a fraction.
    pub expected_return: f64,
    /// Regime label, lowercased: `bull`, `bear`, `range`, …
    pub regime: String,
    /// Whether the risk engine currently permits a new position.
    pub risk_allows_trade: bool,
}

/// An open position, flattened for the same reason.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PositionSnapshot {
    /// Signed: positive long, negative short.
    pub quantity: f64,
    pub average_price: f64,
    /// Unrealized profit as a fraction of cost basis. Negative is a loss.
    pub unrealized_pnl_pct: f64,
}

/// Everything a strategy is allowed to see.
pub struct EvaluationContext<'a> {
    pub candles: &'a [aureon_core::Candle],
    pub price: f64,
    pub cash: f64,
    pub equity: f64,
    /// Equity at the start of the trading day, for the daily loss guard.
    pub day_start_equity: f64,
    pub position: Option<PositionSnapshot>,
    pub ai: Option<AiSnapshot>,
    /// Blended news sentiment in `[-1, 1]`.
    pub news_sentiment: Option<f64>,
    pub market_open: bool,
    pub trades_today: u32,
}

/// An order a strategy wants filled.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OrderIntent {
    pub side: TradeSide,
    pub quantity: f64,
    /// Cash value of the order at the evaluation price.
    pub notional: f64,
}

/// Why nothing was done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocker {
    /// The strategy itself is switched off.
    StrategyDisabled,
    /// Not enough bars for the rules to be evaluated.
    InsufficientHistory { needed: usize, available: usize },
    /// The exchange is shut and the strategy trades only when it is open.
    MarketClosed,
    /// The daily trade count is used up.
    TradeLimitReached { limit: u32 },
    /// The account is down more than the daily loss limit allows.
    DailyLossLimitHit { limit: f64, actual: f64 },
    /// The risk engine refused a new position.
    RiskEngineVeto,
    /// Sizing produced nothing tradable.
    NothingToTrade,
    /// There is no cash for the entry the rule asked for.
    InsufficientCash { required: f64, available: f64 },
    /// The position is already at the ceiling.
    PositionCapReached { cap: f64 },
}

/// The outcome of one evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyDecision {
    pub strategy_id: String,
    /// The rule that fired, or a synthetic name for a guard-driven exit.
    pub matched_rule: Option<String>,
    pub action: Option<Action>,
    pub order: Option<OrderIntent>,
    pub blocked_by: Option<Blocker>,
    /// Human-readable trace of what happened and why.
    pub explanation: Vec<String>,
}

impl StrategyDecision {
    fn blocked(strategy: &Strategy, blocker: Blocker, note: String) -> Self {
        Self {
            strategy_id: strategy.id.clone(),
            matched_rule: None,
            action: None,
            order: None,
            blocked_by: Some(blocker),
            explanation: vec![note],
        }
    }

    /// True when this evaluation wants an order placed.
    pub fn wants_order(&self) -> bool {
        self.order.is_some()
    }
}

pub struct StrategyEngine;

impl StrategyEngine {
    /// Evaluate `strategy` against `context`.
    pub fn evaluate(strategy: &Strategy, context: &EvaluationContext<'_>) -> StrategyDecision {
        if !strategy.enabled {
            return StrategyDecision::blocked(
                strategy,
                Blocker::StrategyDisabled,
                "strategy is switched off".to_string(),
            );
        }

        let needed = strategy.required_history();
        if context.candles.len() < needed {
            return StrategyDecision::blocked(
                strategy,
                Blocker::InsufficientHistory {
                    needed,
                    available: context.candles.len(),
                },
                format!(
                    "needs {needed} bars of history, has {}",
                    context.candles.len()
                ),
            );
        }

        let guards = &strategy.guards;

        // --- 1. Protective guards, before any rule gets a say. -------------
        if let Some(position) = context.position {
            if let Some(stop) = guards.stop_loss_pct {
                if position.unrealized_pnl_pct <= -stop {
                    return Self::exit_decision(
                        strategy,
                        context,
                        "stop loss",
                        format!(
                            "position is down {:.2}%, past the {:.2}% stop",
                            position.unrealized_pnl_pct * 100.0,
                            stop * 100.0
                        ),
                    );
                }
            }
            if let Some(target) = guards.take_profit_pct {
                if position.unrealized_pnl_pct >= target {
                    return Self::exit_decision(
                        strategy,
                        context,
                        "take profit",
                        format!(
                            "position is up {:.2}%, past the {:.2}% target",
                            position.unrealized_pnl_pct * 100.0,
                            target * 100.0
                        ),
                    );
                }
            }
        }

        // --- 2. Blocking guards. ------------------------------------------
        // These run before the rules so a blocked strategy reports the reason
        // rather than a rule that would have fired.
        if guards.only_when_market_open && !context.market_open {
            return StrategyDecision::blocked(
                strategy,
                Blocker::MarketClosed,
                "the exchange is closed".to_string(),
            );
        }

        if let Some(limit) = guards.max_daily_loss_fraction {
            if context.day_start_equity > 0.0 {
                let change = (context.equity - context.day_start_equity) / context.day_start_equity;
                if change <= -limit {
                    return StrategyDecision::blocked(
                        strategy,
                        Blocker::DailyLossLimitHit {
                            limit,
                            actual: change,
                        },
                        format!(
                            "down {:.2}% today, past the {:.2}% daily limit",
                            change * 100.0,
                            limit * 100.0
                        ),
                    );
                }
            }
        }

        if let Some(limit) = guards.max_trades_per_day {
            if context.trades_today >= limit {
                return StrategyDecision::blocked(
                    strategy,
                    Blocker::TradeLimitReached { limit },
                    format!("already placed {} trades today", context.trades_today),
                );
            }
        }

        // --- 3. Rules, in order. -------------------------------------------
        let mut explanation = Vec::new();
        for rule in strategy.rules.iter().filter(|rule| rule.enabled) {
            if !Self::matches(&rule.when, context) {
                continue;
            }

            explanation.push(format!("rule '{}' matched", rule.name));
            if !rule.description.trim().is_empty() {
                explanation.push(rule.description.clone());
            }

            return Self::apply_action(strategy, context, rule, explanation);
        }

        StrategyDecision {
            strategy_id: strategy.id.clone(),
            matched_rule: None,
            action: None,
            order: None,
            blocked_by: None,
            explanation: vec!["no rule matched".to_string()],
        }
    }

    fn exit_decision(
        strategy: &Strategy,
        context: &EvaluationContext<'_>,
        rule_name: &str,
        note: String,
    ) -> StrategyDecision {
        let quantity = context
            .position
            .map(|position| position.quantity.abs())
            .unwrap_or(0.0);
        let side = context
            .position
            .map(|position| {
                if position.quantity > 0.0 {
                    TradeSide::Sell
                } else {
                    TradeSide::Buy
                }
            })
            .unwrap_or(TradeSide::Sell);

        StrategyDecision {
            strategy_id: strategy.id.clone(),
            matched_rule: Some(rule_name.to_string()),
            action: Some(Action::ClosePosition),
            order: (quantity > 0.0).then_some(OrderIntent {
                side,
                quantity,
                notional: quantity * context.price,
            }),
            blocked_by: None,
            explanation: vec![note],
        }
    }

    fn apply_action(
        strategy: &Strategy,
        context: &EvaluationContext<'_>,
        rule: &Rule,
        mut explanation: Vec<String>,
    ) -> StrategyDecision {
        let guards = &strategy.guards;

        let finish = |order: Option<OrderIntent>,
                      blocked_by: Option<Blocker>,
                      explanation: Vec<String>| StrategyDecision {
            strategy_id: strategy.id.clone(),
            matched_rule: Some(rule.name.clone()),
            action: Some(rule.action),
            order,
            blocked_by,
            explanation,
        };

        match rule.action {
            Action::Hold => {
                explanation.push("rule asked to hold".to_string());
                finish(None, None, explanation)
            }

            Action::ClosePosition => {
                let Some(position) = context.position else {
                    explanation.push("nothing to close".to_string());
                    return finish(None, Some(Blocker::NothingToTrade), explanation);
                };
                let quantity = position.quantity.abs();
                if quantity <= 0.0 {
                    return finish(None, Some(Blocker::NothingToTrade), explanation);
                }
                let side = if position.quantity > 0.0 {
                    TradeSide::Sell
                } else {
                    TradeSide::Buy
                };
                finish(
                    Some(OrderIntent {
                        side,
                        quantity,
                        notional: quantity * context.price,
                    }),
                    None,
                    explanation,
                )
            }

            Action::Sell { sizing } => {
                let quantity = match sizing {
                    Sizing::EntirePosition => context
                        .position
                        .map(|position| position.quantity.abs())
                        .unwrap_or(0.0),
                    other => Self::sized_quantity(other, context),
                };

                if quantity <= 0.0 {
                    explanation.push("sizing produced nothing to sell".to_string());
                    return finish(None, Some(Blocker::NothingToTrade), explanation);
                }

                // Never sell more than is held: this engine does not open
                // shorts by accident. A short must be an explicit position the
                // account already carries.
                let held = context
                    .position
                    .map(|position| position.quantity.max(0.0))
                    .unwrap_or(0.0);
                let quantity = quantity.min(held);
                if quantity <= 0.0 {
                    explanation.push("no long position to sell".to_string());
                    return finish(None, Some(Blocker::NothingToTrade), explanation);
                }

                finish(
                    Some(OrderIntent {
                        side: TradeSide::Sell,
                        quantity,
                        notional: quantity * context.price,
                    }),
                    None,
                    explanation,
                )
            }

            Action::Buy { sizing } => {
                if guards.respect_risk_engine {
                    if let Some(ai) = context.ai.as_ref() {
                        if !ai.risk_allows_trade {
                            explanation
                                .push("the risk engine refused a new position".to_string());
                            return finish(None, Some(Blocker::RiskEngineVeto), explanation);
                        }
                    }
                }

                let mut quantity = Self::sized_quantity(sizing, context);
                if quantity <= 0.0 || context.price <= 0.0 {
                    explanation.push("sizing produced nothing to buy".to_string());
                    return finish(None, Some(Blocker::NothingToTrade), explanation);
                }

                // Cap the resulting position, not just this order, so repeated
                // entries cannot creep past the ceiling one fill at a time.
                let held = context
                    .position
                    .map(|position| position.quantity.max(0.0))
                    .unwrap_or(0.0);
                let cap_notional = context.equity * guards.max_position_fraction;
                let held_notional = held * context.price;
                let room = (cap_notional - held_notional).max(0.0);

                if room <= 0.0 {
                    explanation.push(format!(
                        "position already at the {:.0}% cap",
                        guards.max_position_fraction * 100.0
                    ));
                    return finish(
                        None,
                        Some(Blocker::PositionCapReached {
                            cap: guards.max_position_fraction,
                        }),
                        explanation,
                    );
                }

                let room_quantity = room / context.price;
                if quantity > room_quantity {
                    explanation.push(format!(
                        "trimmed to the {:.0}% position cap",
                        guards.max_position_fraction * 100.0
                    ));
                    quantity = room_quantity;
                }

                let notional = quantity * context.price;
                if notional > context.cash {
                    if context.cash <= 0.0 {
                        explanation.push("no cash available".to_string());
                        return finish(
                            None,
                            Some(Blocker::InsufficientCash {
                                required: notional,
                                available: context.cash,
                            }),
                            explanation,
                        );
                    }
                    explanation.push("trimmed to available cash".to_string());
                    quantity = context.cash / context.price;
                }

                if quantity <= 0.0 {
                    return finish(None, Some(Blocker::NothingToTrade), explanation);
                }

                finish(
                    Some(OrderIntent {
                        side: TradeSide::Buy,
                        quantity,
                        notional: quantity * context.price,
                    }),
                    None,
                    explanation,
                )
            }
        }
    }

    /// Turn a sizing rule into a unit quantity.
    fn sized_quantity(sizing: Sizing, context: &EvaluationContext<'_>) -> f64 {
        if context.price <= 0.0 {
            return 0.0;
        }

        let quantity = match sizing {
            Sizing::FractionOfCash { fraction } => context.cash.max(0.0) * fraction / context.price,
            Sizing::FractionOfEquity { fraction } => {
                context.equity.max(0.0) * fraction / context.price
            }
            Sizing::Notional { amount } => amount / context.price,
            Sizing::Quantity { quantity } => quantity,
            Sizing::RiskFraction {
                risk_fraction,
                stop_loss_pct,
            } => {
                // Risk a fixed share of equity: if the stop is hit, the loss is
                // exactly that share. Position = risk budget / loss per unit.
                if stop_loss_pct <= 0.0 {
                    0.0
                } else {
                    let risk_budget = context.equity.max(0.0) * risk_fraction;
                    let loss_per_unit = context.price * stop_loss_pct;
                    if loss_per_unit <= 0.0 {
                        0.0
                    } else {
                        risk_budget / loss_per_unit
                    }
                }
            }
            Sizing::EntirePosition => context
                .position
                .map(|position| position.quantity.abs())
                .unwrap_or(0.0),
        };

        if quantity.is_finite() && quantity > 0.0 {
            quantity
        } else {
            0.0
        }
    }

    /// Does a condition hold right now?
    ///
    /// An indicator with too little history makes its condition false rather
    /// than erroring, so a strategy on a young listing simply does not trade.
    fn matches(condition: &Condition, context: &EvaluationContext<'_>) -> bool {
        match condition {
            Condition::Always => true,

            Condition::IsAbove { left, right } => {
                match (left.value(context.candles), right.value(context.candles)) {
                    (Some(left), Some(right)) => left > right,
                    _ => false,
                }
            }
            Condition::IsBelow { left, right } => {
                match (left.value(context.candles), right.value(context.candles)) {
                    (Some(left), Some(right)) => left < right,
                    _ => false,
                }
            }

            Condition::Crosses {
                left,
                right,
                direction,
            } => Self::crossed(left, right, *direction, context),

            Condition::AiSignalIs { signals } => context
                .ai
                .as_ref()
                .map(|ai| signals.contains(&ai.signal))
                .unwrap_or(false),
            Condition::AiConfidenceAtLeast { threshold } => context
                .ai
                .as_ref()
                .map(|ai| ai.confidence >= *threshold)
                .unwrap_or(false),
            Condition::AiExpectedReturnAtLeast { threshold } => context
                .ai
                .as_ref()
                .map(|ai| ai.expected_return >= *threshold)
                .unwrap_or(false),
            Condition::AiExpectedReturnAtMost { threshold } => context
                .ai
                .as_ref()
                .map(|ai| ai.expected_return <= *threshold)
                .unwrap_or(false),
            Condition::RiskAllowsTrade => context
                .ai
                .as_ref()
                .map(|ai| ai.risk_allows_trade)
                .unwrap_or(false),

            Condition::NewsSentimentAtLeast { threshold } => context
                .news_sentiment
                .map(|value| value >= *threshold)
                .unwrap_or(false),
            Condition::NewsSentimentAtMost { threshold } => context
                .news_sentiment
                .map(|value| value <= *threshold)
                .unwrap_or(false),

            Condition::RegimeIs { regimes } => context
                .ai
                .as_ref()
                .map(|ai| {
                    regimes
                        .iter()
                        .any(|regime| regime.eq_ignore_ascii_case(&ai.regime))
                })
                .unwrap_or(false),

            Condition::HasPosition => context
                .position
                .map(|position| position.quantity.abs() > 0.0)
                .unwrap_or(false),
            Condition::NoPosition => context
                .position
                .map(|position| position.quantity.abs() <= 0.0)
                .unwrap_or(true),
            Condition::PositionGainAtLeast { fraction } => context
                .position
                .map(|position| position.unrealized_pnl_pct >= *fraction)
                .unwrap_or(false),
            Condition::PositionLossAtLeast { fraction } => context
                .position
                .map(|position| position.unrealized_pnl_pct <= -fraction.abs())
                .unwrap_or(false),

            Condition::MarketOpen => context.market_open,

            Condition::All { conditions } => conditions
                .iter()
                .all(|inner| Self::matches(inner, context)),
            Condition::Any { conditions } => conditions
                .iter()
                .any(|inner| Self::matches(inner, context)),
            Condition::Not { condition } => !Self::matches(condition, context),
        }
    }

    /// Did `left` cross `right` on the most recent bar?
    ///
    /// Evaluated by recomputing both indicators one bar back, which is why a
    /// cross condition declares an extra bar of required history.
    fn crossed(
        left: &Indicator,
        right: &Indicator,
        direction: CrossDirection,
        context: &EvaluationContext<'_>,
    ) -> bool {
        if context.candles.len() < 2 {
            return false;
        }
        let previous = &context.candles[..context.candles.len() - 1];

        let (Some(left_now), Some(right_now)) =
            (left.value(context.candles), right.value(context.candles))
        else {
            return false;
        };
        let (Some(left_before), Some(right_before)) = (left.value(previous), right.value(previous))
        else {
            return false;
        };

        match direction {
            CrossDirection::Above => left_before <= right_before && left_now > right_now,
            CrossDirection::Below => left_before >= right_before && left_now < right_now,
        }
    }
}
