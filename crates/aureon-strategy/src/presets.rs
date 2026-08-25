//! Ready-made strategies.
//!
//! These exist so the bot builder opens with something that works rather than
//! an empty form, and so the documentation has concrete examples. Each is a
//! textbook pattern, not a recommendation — every one of them loses money in
//! the regime it was not designed for, which is exactly why the guards are on.

use aureon_core::Timeframe;

use crate::{
    indicator::Indicator,
    rules::{Action, Condition, Rule, Sizing, Strategy, StrategyGuards, StrategyInstrument},
};

fn instrument(symbol: &str, asset_class: &str, exchange: Option<&str>) -> StrategyInstrument {
    StrategyInstrument {
        symbol: symbol.to_string(),
        asset_class: asset_class.to_string(),
        exchange: exchange.map(str::to_string),
    }
}

/// Buy a breakout above the 20-bar high while the trend is up; exit on a close
/// back below the 20-bar average.
///
/// Trend following: a handful of large winners paying for many small losses.
/// It performs badly in a range, which is what the stop is for.
pub fn momentum_breakout() -> Strategy {
    Strategy {
        id: "preset-momentum-breakout".to_string(),
        name: "Momentum breakout".to_string(),
        description: "Enters on a 20-bar high while price is above its 50-bar average. \
                      Trend following: expect many small losses and a few large wins."
            .to_string(),
        author: "Aureon".to_string(),
        version: "1".to_string(),
        instruments: vec![instrument("AAPL", "stock", Some("NASDAQ"))],
        timeframe: Timeframe::D1,
        rules: vec![
            Rule {
                name: "Exit on trend break".to_string(),
                description: "Close once price loses the 20-bar average.".to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::HasPosition,
                        Condition::IsBelow {
                            left: Indicator::Close,
                            right: Indicator::Sma { period: 20 },
                        },
                    ],
                },
                action: Action::Sell {
                    sizing: Sizing::EntirePosition,
                },
                enabled: true,
            },
            Rule {
                name: "Enter on breakout".to_string(),
                description: "New 20-bar high while the longer trend is up.".to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::NoPosition,
                        Condition::IsAbove {
                            left: Indicator::Close,
                            right: Indicator::Sma { period: 50 },
                        },
                        Condition::IsAbove {
                            left: Indicator::Close,
                            // Compare against the prior high, not today's.
                            right: Indicator::Scaled {
                                of: Box::new(Indicator::HighestHigh { period: 20 }),
                                factor: 0.999,
                            },
                        },
                    ],
                },
                action: Action::Buy {
                    sizing: Sizing::RiskFraction {
                        risk_fraction: 0.01,
                        stop_loss_pct: 0.08,
                    },
                },
                enabled: true,
            },
        ],
        guards: StrategyGuards {
            max_position_fraction: 0.25,
            stop_loss_pct: Some(0.08),
            take_profit_pct: None,
            max_trades_per_day: Some(4),
            max_daily_loss_fraction: Some(0.04),
            respect_risk_engine: true,
            only_when_market_open: true,
        },
        enabled: false,
    }
}

/// Buy oversold dips inside an uptrend, sell when the bounce completes.
///
/// The mirror image of the breakout: many small wins and the occasional large
/// loss when a dip keeps going. The stop is what bounds that tail.
pub fn dip_buyer() -> Strategy {
    Strategy {
        id: "preset-dip-buyer".to_string(),
        name: "Oversold dip".to_string(),
        description: "Buys RSI below 30 while price holds its 100-bar average, and sells \
                      the bounce back above RSI 55. Expect many small wins and rare large \
                      losses."
            .to_string(),
        author: "Aureon".to_string(),
        version: "1".to_string(),
        instruments: vec![instrument("7203", "stock", Some("TSE"))],
        timeframe: Timeframe::D1,
        rules: vec![
            Rule {
                name: "Sell the bounce".to_string(),
                description: "Momentum has recovered; take the trade off.".to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::HasPosition,
                        Condition::IsAbove {
                            left: Indicator::Rsi { period: 14 },
                            right: Indicator::Constant { value: 55.0 },
                        },
                    ],
                },
                action: Action::Sell {
                    sizing: Sizing::EntirePosition,
                },
                enabled: true,
            },
            Rule {
                name: "Buy the dip".to_string(),
                description: "Oversold, but the longer trend is intact.".to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::NoPosition,
                        Condition::IsBelow {
                            left: Indicator::Rsi { period: 14 },
                            right: Indicator::Constant { value: 30.0 },
                        },
                        Condition::IsAbove {
                            left: Indicator::Close,
                            right: Indicator::Sma { period: 100 },
                        },
                    ],
                },
                action: Action::Buy {
                    sizing: Sizing::FractionOfCash { fraction: 0.2 },
                },
                enabled: true,
            },
        ],
        guards: StrategyGuards {
            max_position_fraction: 0.2,
            stop_loss_pct: Some(0.1),
            take_profit_pct: Some(0.15),
            max_trades_per_day: Some(3),
            max_daily_loss_fraction: Some(0.04),
            respect_risk_engine: true,
            only_when_market_open: true,
        },
        enabled: false,
    }
}

/// Act only when the AI, the news, and the trend agree.
///
/// Deliberately hard to trigger. Requiring three independent signals to line up
/// trades rarely, which is the point: most bars are noise.
pub fn ai_consensus() -> Strategy {
    Strategy {
        id: "preset-ai-consensus".to_string(),
        name: "AI consensus".to_string(),
        description: "Buys only when the model is confident, the news is positive, and price \
                      is above its 50-bar average. Trades rarely by design."
            .to_string(),
        author: "Aureon".to_string(),
        version: "1".to_string(),
        instruments: vec![instrument("BTCUSD", "crypto", None)],
        timeframe: Timeframe::H1,
        rules: vec![
            Rule {
                name: "Exit on a bearish turn".to_string(),
                description: "The model has flipped; step aside.".to_string(),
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
                name: "Enter on consensus".to_string(),
                description: "Model, news, and trend all point the same way.".to_string(),
                when: Condition::All {
                    conditions: vec![
                        Condition::NoPosition,
                        Condition::AiConfidenceAtLeast { threshold: 0.6 },
                        Condition::AiExpectedReturnAtLeast { threshold: 0.01 },
                        Condition::NewsSentimentAtLeast { threshold: 0.1 },
                        Condition::RiskAllowsTrade,
                        Condition::IsAbove {
                            left: Indicator::Close,
                            right: Indicator::Sma { period: 50 },
                        },
                    ],
                },
                action: Action::Buy {
                    sizing: Sizing::RiskFraction {
                        risk_fraction: 0.0075,
                        stop_loss_pct: 0.06,
                    },
                },
                enabled: true,
            },
        ],
        guards: StrategyGuards {
            max_position_fraction: 0.15,
            stop_loss_pct: Some(0.06),
            take_profit_pct: Some(0.12),
            max_trades_per_day: Some(6),
            max_daily_loss_fraction: Some(0.03),
            respect_risk_engine: true,
            // Crypto never closes, so this is a no-op there; it still protects
            // the strategy if it is retargeted at an equity.
            only_when_market_open: true,
        },
        enabled: false,
    }
}

/// The id reserved for the built-in AI trader.
///
/// Reserved rather than stored: auto mode has to work the moment a user turns
/// it on, and requiring them to author a bot first makes "AI mode" a setting
/// that does nothing until you have done the work it was supposed to save.
/// Nothing is installed on the account, so there is nothing to break, nothing
/// to migrate, and no copy that can drift from this one.
pub const AUREON_AI_ID: &str = "aureon-ai";

/// The strategy auto mode runs when the user has not written their own.
///
/// Deliberately cautious. It is trading unattended, on someone's behalf,
/// against a target they set — so it wants agreement from the model, the
/// news and the trend before it buys, sizes by risk rather than by cash, and
/// keeps every guard on. A demo book is for learning whether this works, and
/// a bot that trades constantly teaches mostly about spread.
///
/// `symbol` retargets it: one instance per instrument, so a decision about
/// one never depends on a position in another.
pub fn aureon_ai(symbol: &str, asset_class: &str, exchange: Option<&str>) -> Strategy {
    let mut strategy = ai_consensus();
    strategy.id = AUREON_AI_ID.to_string();
    strategy.name = "Aureon AI".to_string();
    strategy.description = "Buys when the model, the news and the trend agree, sizes by risk,                             and stands aside when the risk engine says so. Trades rarely by                             design."
        .to_string();
    strategy.instruments = vec![instrument(symbol, asset_class, exchange)];
    // Daily, not hourly. Its deepest condition is a 50-bar average, and an
    // intraday series for an equity does not reach back 50 bars -- the rule
    // could never fire, so the AI would run every cycle and do nothing
    // forever while reporting itself as active. Daily also suits a strategy
    // whose whole design is to trade rarely.
    strategy.timeframe = Timeframe::D1;
    // Enabled, unlike the presets, which are templates a user copies. This one
    // is what runs.
    strategy.enabled = true;
    strategy
}

/// Every shipped preset.
///
/// The built-in AI is not among them: presets are templates to copy and edit,
/// and this one is not editable — it is what auto mode runs.
pub fn all() -> Vec<Strategy> {
    vec![momentum_breakout(), dip_buyer(), ai_consensus()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_validates() {
        for strategy in all() {
            let issues = strategy.validate();
            assert!(issues.is_empty(), "{} : {issues:#?}", strategy.name);
        }
    }

    #[test]
    fn presets_ship_switched_off() {
        // A preset must never start trading just because it was listed.
        for strategy in all() {
            assert!(!strategy.enabled, "{} ships enabled", strategy.name);
        }
    }

    #[test]
    fn every_preset_keeps_its_guards() {
        for strategy in all() {
            assert!(
                strategy.guards.respect_risk_engine,
                "{} disables the risk engine",
                strategy.name
            );
            assert!(
                strategy.guards.stop_loss_pct.is_some(),
                "{} has no stop loss",
                strategy.name
            );
            assert!(
                strategy.guards.max_position_fraction <= 0.25,
                "{} allows an oversized position",
                strategy.name
            );
        }
    }

    #[test]
    fn preset_ids_are_unique() {
        let mut ids: Vec<String> = all().into_iter().map(|strategy| strategy.id).collect();
        let before = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(before, ids.len(), "preset ids collide");
    }

    #[test]
    fn exit_rules_come_before_entry_rules() {
        // Rules are first-match; an entry listed first would starve the exit.
        for strategy in all() {
            let first = &strategy.rules[0];
            assert!(
                matches!(first.action, Action::Sell { .. } | Action::ClosePosition),
                "{} evaluates an entry before its exit",
                strategy.name
            );
        }
    }

    #[test]
    fn presets_round_trip_through_json() {
        for strategy in all() {
            let json = serde_json::to_string(&strategy).unwrap();
            let restored: Strategy = serde_json::from_str(&json).unwrap();
            assert_eq!(strategy, restored);
        }
    }

    #[test]
    fn the_cross_direction_type_is_usable_from_presets() {
        // Keeps the import honest: presets may not use it today, but the
        // builder exposes it, so it must stay constructible here.
        let condition = Condition::Crosses {
            left: Indicator::Ema { period: 12 },
            right: Indicator::Ema { period: 26 },
            direction: crate::rules::CrossDirection::Above,
        };
        let json = serde_json::to_string(&condition).unwrap();
        assert_eq!(serde_json::from_str::<Condition>(&json).unwrap(), condition);
    }
}

#[cfg(test)]
mod built_in_ai_tests {
    use super::*;

    #[test]
    fn the_built_in_ai_is_given_enough_history_for_its_own_rules() {
        // Found in production logs: it inherited an hourly timeframe while
        // asking for a 50-bar average, and an intraday equity series does not
        // reach back that far. It ran every cycle and did nothing, for ever,
        // while reporting itself as active.
        let strategy = aureon_ai("7203", "stock", Some("TSE"));
        assert_eq!(strategy.timeframe, Timeframe::D1);
    }

    #[test]
    fn the_built_in_ai_is_enabled_and_the_presets_are_not() {
        // Presets are templates a user copies and switches on deliberately.
        // The built-in one is what auto mode actually runs.
        assert!(aureon_ai("AAPL", "stock", Some("NASDAQ")).enabled);
        for preset in all() {
            assert!(!preset.enabled, "{} shipped enabled", preset.id);
        }
    }

    #[test]
    fn the_built_in_ai_keeps_the_risk_engine_on() {
        // It trades unattended. The guard is not the user's to remove here.
        let strategy = aureon_ai("AAPL", "stock", Some("NASDAQ"));
        assert!(strategy.guards.respect_risk_engine);
        assert!(strategy.guards.stop_loss_pct.is_some());
        assert!(strategy.guards.max_daily_loss_fraction.is_some());
    }

    #[test]
    fn retargeting_replaces_the_instrument_rather_than_adding_to_it() {
        // One instance per instrument, so a decision about one never depends
        // on a position in another.
        let strategy = aureon_ai("7203", "stock", Some("TSE"));
        assert_eq!(strategy.instruments.len(), 1);
        assert_eq!(strategy.instruments[0].symbol, "7203");
        assert_eq!(strategy.instruments[0].exchange.as_deref(), Some("TSE"));
    }

    #[test]
    fn the_built_in_ai_has_the_reserved_id() {
        assert_eq!(aureon_ai("AAPL", "stock", None).id, AUREON_AI_ID);
        // And no preset may claim it, or one would shadow the other.
        for preset in all() {
            assert_ne!(preset.id, AUREON_AI_ID);
        }
    }
}
