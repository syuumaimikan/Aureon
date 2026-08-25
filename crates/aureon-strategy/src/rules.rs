//! The strategy document: conditions, actions, guards.
//!
//! A strategy is plain data. It serializes to JSON, which means the same
//! structure is the bot definition, the shareable plugin format, and the thing
//! a UI builder edits — there is no separate "compiled" representation that
//! could drift from what the user was shown.

use aureon_core::{SignalDirection, Timeframe};
use serde::{Deserialize, Serialize};

use crate::indicator::Indicator;

/// Which way an indicator crossed another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossDirection {
    /// Was at or below, is now above.
    Above,
    /// Was at or above, is now below.
    Below,
}

/// A test a rule applies to the current market state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition {
    /// `left` is greater than `right`.
    IsAbove { left: Indicator, right: Indicator },
    /// `left` is less than `right`.
    IsBelow { left: Indicator, right: Indicator },
    /// `left` crossed `right` on the most recent bar.
    Crosses {
        left: Indicator,
        right: Indicator,
        direction: CrossDirection,
    },

    /// The AI's directional call is one of these.
    AiSignalIs { signals: Vec<SignalDirection> },
    /// The AI's confidence is at least this.
    AiConfidenceAtLeast { threshold: f64 },
    /// The AI's expected return over its horizon is at least this fraction.
    AiExpectedReturnAtLeast { threshold: f64 },
    /// The AI's expected return is at most this fraction.
    AiExpectedReturnAtMost { threshold: f64 },
    /// The risk engine currently permits a new position.
    RiskAllowsTrade,

    /// Blended news sentiment is at least this, in `[-1, 1]`.
    NewsSentimentAtLeast { threshold: f64 },
    /// Blended news sentiment is at most this.
    NewsSentimentAtMost { threshold: f64 },

    /// The detected market regime is one of these.
    RegimeIs { regimes: Vec<String> },

    /// A position is open in this instrument.
    HasPosition,
    /// No position is open.
    NoPosition,
    /// The open position is up by at least this fraction.
    PositionGainAtLeast { fraction: f64 },
    /// The open position is down by at least this fraction (given positive).
    PositionLossAtLeast { fraction: f64 },

    /// The exchange is trading right now.
    MarketOpen,

    /// Every inner condition holds.
    All { conditions: Vec<Condition> },
    /// At least one inner condition holds.
    Any { conditions: Vec<Condition> },
    /// The inner condition does not hold.
    Not { condition: Box<Condition> },
    /// Always true. Useful as the last rule in a list.
    Always,
}

/// How much to trade.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Sizing {
    /// A share of available cash.
    FractionOfCash { fraction: f64 },
    /// A share of total equity.
    FractionOfEquity { fraction: f64 },
    /// A fixed cash amount.
    Notional { amount: f64 },
    /// A fixed number of units.
    Quantity { quantity: f64 },
    /// Risk a fixed share of equity, sized so that hitting `stop_loss_pct`
    /// loses exactly that much.
    ///
    /// This is the sizing that keeps a losing streak survivable, because the
    /// loss per trade is bounded by choice rather than by luck.
    RiskFraction {
        risk_fraction: f64,
        stop_loss_pct: f64,
    },
    /// Everything currently held. Only meaningful for a sell.
    EntirePosition,
}

/// What a matched rule does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Buy {
        sizing: Sizing,
    },
    Sell {
        sizing: Sizing,
    },
    /// Flatten whatever is held.
    ClosePosition,
    /// Explicitly do nothing, stopping later rules from being considered.
    Hold,
}

/// One `when this, do that` pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub when: Condition,
    pub action: Action,
    /// Skip this rule without deleting it.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// Limits applied after a rule matches, regardless of what it asked for.
///
/// Guards are separate from rules on purpose. A rule expresses intent; a guard
/// expresses what the account will tolerate. Someone editing a rule in the UI
/// should not be able to remove the ceiling by accident.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrategyGuards {
    /// Hard cap on how much of equity a single position may become.
    pub max_position_fraction: f64,
    /// Close automatically at this loss, as a positive fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_loss_pct: Option<f64>,
    /// Close automatically at this gain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_profit_pct: Option<f64>,
    /// Refuse further entries after this many fills today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_trades_per_day: Option<u32>,
    /// Stop trading for the day once the account is down this much.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_daily_loss_fraction: Option<f64>,
    /// Let the risk engine veto entries. On by default, and turning it off is
    /// a deliberate act.
    #[serde(default = "default_true")]
    pub respect_risk_engine: bool,
    /// Only trade while the exchange is open, so fills use a price the market
    /// is actually making.
    #[serde(default = "default_true")]
    pub only_when_market_open: bool,
}

impl Default for StrategyGuards {
    fn default() -> Self {
        Self {
            max_position_fraction: 0.25,
            stop_loss_pct: Some(0.08),
            take_profit_pct: None,
            max_trades_per_day: Some(10),
            max_daily_loss_fraction: Some(0.05),
            respect_risk_engine: true,
            only_when_market_open: true,
        }
    }
}

/// An instrument a strategy trades.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyInstrument {
    pub symbol: String,
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
}

/// A complete, shareable trading bot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Strategy {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Who wrote it. Carried through so a shared strategy keeps its attribution.
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_version")]
    pub version: String,
    pub instruments: Vec<StrategyInstrument>,
    pub timeframe: Timeframe,
    /// Rules are evaluated in order; the first match wins.
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub guards: StrategyGuards,
    #[serde(default)]
    pub enabled: bool,
}

fn default_version() -> String {
    "1".to_string()
}

/// Why a strategy document was rejected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyIssue {
    pub field: String,
    pub message: String,
}

impl Strategy {
    /// Check a strategy is coherent before it is allowed to trade.
    ///
    /// Returns every problem at once rather than the first, so a UI can show a
    /// complete list instead of making the user fix them one at a time.
    pub fn validate(&self) -> Vec<StrategyIssue> {
        let mut issues = Vec::new();
        // Builds an issue rather than pushing one: a closure that captured
        // `issues` would hold the borrow for its whole scope, and the sizing
        // checks below need `&mut issues` of their own.
        let issue = |field: &str, message: &str| StrategyIssue {
            field: field.to_string(),
            message: message.to_string(),
        };

        if self.name.trim().is_empty() {
            issues.push(issue("name", "a strategy needs a name"));
        }
        if self.instruments.is_empty() {
            issues.push(issue(
                "instruments",
                "a strategy must trade at least one instrument",
            ));
        }
        if self.rules.is_empty() {
            issues.push(issue("rules", "a strategy needs at least one rule"));
        }
        if self.rules.iter().all(|rule| !rule.enabled) {
            issues.push(issue(
                "rules",
                "every rule is disabled, so this strategy can never act",
            ));
        }

        for instrument in &self.instruments {
            if instrument.symbol.trim().is_empty() {
                issues.push(issue("instruments", "an instrument has no symbol"));
            }
            if instrument
                .asset_class
                .parse::<aureon_core::AssetClass>()
                .is_err()
            {
                issues.push(issue(
                    "instruments",
                    &format!("unsupported asset class '{}'", instrument.asset_class),
                ));
            }
        }

        for (index, rule) in self.rules.iter().enumerate() {
            if rule.name.trim().is_empty() {
                issues.push(issue(
                    &format!("rules[{index}].name"),
                    "a rule needs a name",
                ));
            }
        }

        for (index, rule) in self.rules.iter().enumerate() {
            validate_sizing(&rule.action, index, &mut issues);
        }

        let guards = &self.guards;
        if !(0.0..=1.0).contains(&guards.max_position_fraction)
            || guards.max_position_fraction <= 0.0
        {
            issues.push(issue(
                "guards.max_position_fraction",
                "must be greater than 0 and at most 1",
            ));
        }
        if let Some(stop) = guards.stop_loss_pct {
            if !(0.0..1.0).contains(&stop) || stop <= 0.0 {
                issues.push(issue("guards.stop_loss_pct", "must be between 0 and 1"));
            }
        }
        if let Some(target) = guards.take_profit_pct {
            if target <= 0.0 {
                issues.push(issue("guards.take_profit_pct", "must be greater than 0"));
            }
        }
        if let Some(limit) = guards.max_daily_loss_fraction {
            if !(0.0..1.0).contains(&limit) || limit <= 0.0 {
                issues.push(issue(
                    "guards.max_daily_loss_fraction",
                    "must be between 0 and 1",
                ));
            }
        }

        issues
    }

    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    /// Bars of history the rules need before any of them can be evaluated.
    pub fn required_history(&self) -> usize {
        self.rules
            .iter()
            .filter(|rule| rule.enabled)
            .map(|rule| condition_history(&rule.when))
            // The cross conditions need one extra bar to see a previous value.
            .max()
            .unwrap_or(1)
            .max(2)
    }
}

fn validate_sizing(action: &Action, index: usize, issues: &mut Vec<StrategyIssue>) {
    let sizing = match action {
        Action::Buy { sizing } | Action::Sell { sizing } => *sizing,
        Action::ClosePosition | Action::Hold => return,
    };

    let mut push = |message: &str| {
        issues.push(StrategyIssue {
            field: format!("rules[{index}].action.sizing"),
            message: message.to_string(),
        });
    };

    match sizing {
        Sizing::FractionOfCash { fraction } | Sizing::FractionOfEquity { fraction } => {
            if !(0.0..=1.0).contains(&fraction) || fraction <= 0.0 {
                push("fraction must be greater than 0 and at most 1");
            }
        }
        Sizing::Notional { amount } => {
            if amount <= 0.0 {
                push("notional amount must be greater than 0");
            }
        }
        Sizing::Quantity { quantity } => {
            if quantity <= 0.0 {
                push("quantity must be greater than 0");
            }
        }
        Sizing::RiskFraction {
            risk_fraction,
            stop_loss_pct,
        } => {
            if !(0.0..=1.0).contains(&risk_fraction) || risk_fraction <= 0.0 {
                push("risk_fraction must be greater than 0 and at most 1");
            }
            if !(0.0..1.0).contains(&stop_loss_pct) || stop_loss_pct <= 0.0 {
                push("stop_loss_pct must be between 0 and 1");
            }
        }
        Sizing::EntirePosition => {
            if matches!(action, Action::Buy { .. }) {
                push("entire_position sizing only makes sense when selling");
            }
        }
    }
}

/// Deepest history requirement across a condition tree.
fn condition_history(condition: &Condition) -> usize {
    match condition {
        Condition::IsAbove { left, right } | Condition::IsBelow { left, right } => {
            left.required_history().max(right.required_history())
        }
        Condition::Crosses { left, right, .. } => {
            // A cross compares this bar against the previous one.
            left.required_history().max(right.required_history()) + 1
        }
        Condition::All { conditions } | Condition::Any { conditions } => {
            conditions.iter().map(condition_history).max().unwrap_or(1)
        }
        Condition::Not { condition } => condition_history(condition),
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strategy_with(rules: Vec<Rule>) -> Strategy {
        Strategy {
            id: "test".to_string(),
            name: "Test".to_string(),
            description: String::new(),
            author: String::new(),
            version: "1".to_string(),
            instruments: vec![StrategyInstrument {
                symbol: "AAPL".to_string(),
                asset_class: "stock".to_string(),
                exchange: Some("NASDAQ".to_string()),
            }],
            timeframe: Timeframe::D1,
            rules,
            guards: StrategyGuards::default(),
            enabled: true,
        }
    }

    fn buy_rule() -> Rule {
        Rule {
            name: "buy".to_string(),
            description: String::new(),
            when: Condition::Always,
            action: Action::Buy {
                sizing: Sizing::FractionOfCash { fraction: 0.2 },
            },
            enabled: true,
        }
    }

    #[test]
    fn a_well_formed_strategy_validates() {
        assert!(strategy_with(vec![buy_rule()]).is_valid());
    }

    #[test]
    fn validation_reports_every_problem_at_once() {
        let mut strategy = strategy_with(vec![]);
        strategy.name = "  ".to_string();
        strategy.instruments.clear();

        let issues = strategy.validate();
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        assert!(fields.contains(&"name"), "{issues:#?}");
        assert!(fields.contains(&"instruments"), "{issues:#?}");
        assert!(fields.contains(&"rules"), "{issues:#?}");
    }

    #[test]
    fn a_strategy_with_only_disabled_rules_is_rejected() {
        let mut rule = buy_rule();
        rule.enabled = false;
        let issues = strategy_with(vec![rule]).validate();
        assert!(issues
            .iter()
            .any(|issue| issue.message.contains("disabled")));
    }

    #[test]
    fn nonsense_sizing_is_rejected() {
        for sizing in [
            Sizing::FractionOfCash { fraction: 0.0 },
            Sizing::FractionOfCash { fraction: 1.5 },
            Sizing::Notional { amount: -100.0 },
            Sizing::Quantity { quantity: 0.0 },
            Sizing::RiskFraction {
                risk_fraction: 0.01,
                stop_loss_pct: 0.0,
            },
        ] {
            let mut rule = buy_rule();
            rule.action = Action::Buy { sizing };
            assert!(
                !strategy_with(vec![rule]).is_valid(),
                "{sizing:?} should not validate"
            );
        }
    }

    #[test]
    fn buying_an_entire_position_is_rejected() {
        // "Sell everything" is meaningful; "buy everything" is not.
        let mut rule = buy_rule();
        rule.action = Action::Buy {
            sizing: Sizing::EntirePosition,
        };
        assert!(!strategy_with(vec![rule]).is_valid());

        let mut sell = buy_rule();
        sell.action = Action::Sell {
            sizing: Sizing::EntirePosition,
        };
        assert!(strategy_with(vec![sell]).is_valid());
    }

    #[test]
    fn an_unsupported_asset_class_is_rejected() {
        let mut strategy = strategy_with(vec![buy_rule()]);
        strategy.instruments[0].asset_class = "tulips".to_string();
        assert!(!strategy.is_valid());
    }

    #[test]
    fn guards_are_bounded() {
        let mut strategy = strategy_with(vec![buy_rule()]);
        strategy.guards.max_position_fraction = 3.0;
        assert!(!strategy.is_valid());

        strategy.guards.max_position_fraction = 0.5;
        strategy.guards.stop_loss_pct = Some(1.5);
        assert!(!strategy.is_valid());
    }

    #[test]
    fn defaults_are_conservative() {
        let guards = StrategyGuards::default();
        assert!(guards.respect_risk_engine, "the risk gate must default on");
        assert!(guards.only_when_market_open);
        assert!(guards.max_position_fraction <= 0.25);
        assert!(guards.stop_loss_pct.is_some());
        assert!(guards.max_daily_loss_fraction.is_some());
    }

    #[test]
    fn required_history_covers_the_deepest_indicator() {
        let rule = Rule {
            name: "cross".to_string(),
            description: String::new(),
            when: Condition::All {
                conditions: vec![
                    Condition::IsAbove {
                        left: Indicator::Close,
                        right: Indicator::Sma { period: 50 },
                    },
                    Condition::Crosses {
                        left: Indicator::Ema { period: 12 },
                        right: Indicator::Ema { period: 200 },
                        direction: CrossDirection::Above,
                    },
                ],
            },
            action: Action::Buy {
                sizing: Sizing::FractionOfCash { fraction: 0.1 },
            },
            enabled: true,
        };

        // The 200-period EMA inside a cross needs 201 bars.
        assert_eq!(strategy_with(vec![rule]).required_history(), 201);
    }

    #[test]
    fn strategies_round_trip_through_json() {
        let strategy = strategy_with(vec![buy_rule()]);
        let json = serde_json::to_string_pretty(&strategy).unwrap();
        let restored: Strategy = serde_json::from_str(&json).unwrap();
        assert_eq!(strategy, restored);
    }

    #[test]
    fn omitted_guards_fall_back_to_the_safe_defaults() {
        // A shared strategy that forgot its guards must not trade unguarded.
        let json = r#"{
            "id": "x", "name": "X",
            "instruments": [{ "symbol": "AAPL", "asset_class": "stock" }],
            "timeframe": "d1",
            "rules": [{
                "name": "buy",
                "when": { "type": "always" },
                "action": { "type": "buy", "sizing": { "type": "fraction_of_cash", "fraction": 0.1 } }
            }]
        }"#;

        let strategy: Strategy = serde_json::from_str(json).unwrap();
        assert!(strategy.guards.respect_risk_engine);
        assert!(strategy.guards.only_when_market_open);
        assert!(strategy.guards.stop_loss_pct.is_some());
        assert!(strategy.is_valid());
    }
}
