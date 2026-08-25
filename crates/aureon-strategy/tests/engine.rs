//! Behavioural tests for the strategy engine.
//!
//! These live outside the module because they are about the *contract* a bot
//! author relies on — most importantly that guards outrank rules. A downloaded
//! strategy must not be able to talk the account into an oversized position, a
//! trade on a shut exchange, or another entry after the day's loss limit.

use aureon_core::{Candle, SignalDirection, Timeframe, TradeSide};
use aureon_strategy::{
    engine::Blocker, Action, AiSnapshot, Condition, EvaluationContext, Indicator, PositionSnapshot,
    Rule, Sizing, Strategy, StrategyEngine, StrategyGuards, StrategyInstrument,
};
use chrono::{Duration, Utc};
use rust_decimal::Decimal;

fn candles(prices: &[f64]) -> Vec<Candle> {
    let now = Utc::now();
    prices
        .iter()
        .enumerate()
        .map(|(index, price)| {
            let decimal =
                |value: f64| Decimal::from_str_exact(&format!("{value:.6}")).expect("decimal");
            Candle {
                timestamp: now + Duration::days(index as i64),
                open: decimal(*price),
                high: decimal(price * 1.01),
                low: decimal(price * 0.99),
                close: decimal(*price),
                volume: Decimal::new(1_000, 0),
            }
        })
        .collect()
}

fn flat_series(count: usize) -> Vec<Candle> {
    candles(&vec![100.0; count])
}

fn strategy(rules: Vec<Rule>, guards: StrategyGuards) -> Strategy {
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
        guards,
        enabled: true,
    }
}

fn always_buy(fraction: f64) -> Rule {
    Rule {
        name: "buy".to_string(),
        description: String::new(),
        when: Condition::Always,
        action: Action::Buy {
            sizing: Sizing::FractionOfCash { fraction },
        },
        enabled: true,
    }
}

fn context<'a>(candles: &'a [Candle]) -> EvaluationContext<'a> {
    EvaluationContext {
        candles,
        price: 100.0,
        cash: 10_000.0,
        equity: 10_000.0,
        day_start_equity: 10_000.0,
        position: None,
        ai: Some(AiSnapshot {
            signal: SignalDirection::Buy,
            confidence: 0.7,
            expected_return: 0.02,
            regime: "bull".to_string(),
            risk_allows_trade: true,
        }),
        news_sentiment: Some(0.2),
        market_open: true,
        trades_today: 0,
    }
}

// ------------------------------------------------------------ basic firing

#[test]
fn a_matching_rule_produces_an_order() {
    let series = flat_series(60);
    let decision = StrategyEngine::evaluate(
        &strategy(vec![always_buy(0.2)], StrategyGuards::default()),
        &context(&series),
    );

    let order = decision.order.expect("should produce an order");
    assert_eq!(order.side, TradeSide::Buy);
    // 20% of 10,000 at 100 = 20 units.
    assert!((order.quantity - 20.0).abs() < 1e-9, "{order:?}");
    assert_eq!(decision.matched_rule.as_deref(), Some("buy"));
}

#[test]
fn rules_are_first_match_wins() {
    let series = flat_series(60);
    let mut first = always_buy(0.1);
    first.name = "first".to_string();
    let mut second = always_buy(0.9);
    second.name = "second".to_string();

    let decision = StrategyEngine::evaluate(
        &strategy(vec![first, second], StrategyGuards::default()),
        &context(&series),
    );
    assert_eq!(decision.matched_rule.as_deref(), Some("first"));
}

#[test]
fn a_disabled_rule_is_skipped() {
    let series = flat_series(60);
    let mut disabled = always_buy(0.1);
    disabled.name = "disabled".to_string();
    disabled.enabled = false;
    let mut live = always_buy(0.1);
    live.name = "live".to_string();

    let decision = StrategyEngine::evaluate(
        &strategy(vec![disabled, live], StrategyGuards::default()),
        &context(&series),
    );
    assert_eq!(decision.matched_rule.as_deref(), Some("live"));
}

#[test]
fn a_disabled_strategy_never_acts() {
    let series = flat_series(60);
    let mut spec = strategy(vec![always_buy(0.2)], StrategyGuards::default());
    spec.enabled = false;

    let decision = StrategyEngine::evaluate(&spec, &context(&series));
    assert_eq!(decision.blocked_by, Some(Blocker::StrategyDisabled));
    assert!(decision.order.is_none());
}

#[test]
fn too_little_history_blocks_evaluation() {
    // A rule needing SMA(200) must not fire on a 10-bar series.
    let series = flat_series(10);
    let rule = Rule {
        name: "trend".to_string(),
        description: String::new(),
        when: Condition::IsAbove {
            left: Indicator::Close,
            right: Indicator::Sma { period: 200 },
        },
        action: Action::Buy {
            sizing: Sizing::FractionOfCash { fraction: 0.2 },
        },
        enabled: true,
    };

    let decision = StrategyEngine::evaluate(
        &strategy(vec![rule], StrategyGuards::default()),
        &context(&series),
    );
    assert!(matches!(
        decision.blocked_by,
        Some(Blocker::InsufficientHistory { .. })
    ));
}

// ---------------------------------------------------- guards outrank rules

#[test]
fn the_position_cap_trims_an_oversized_rule() {
    // The rule asks for all the cash; the cap allows 10% of equity.
    let series = flat_series(60);
    let guards = StrategyGuards {
        max_position_fraction: 0.1,
        ..StrategyGuards::default()
    };

    let decision =
        StrategyEngine::evaluate(&strategy(vec![always_buy(1.0)], guards), &context(&series));

    let order = decision.order.expect("should still trade, but smaller");
    assert!(
        (order.notional - 1_000.0).abs() < 1e-6,
        "expected the 10% cap to bind, got {order:?}"
    );
}

#[test]
fn the_cap_counts_the_existing_position_not_just_this_order() {
    // Already at the ceiling: a further entry must be refused outright, or a
    // strategy could creep past the cap one fill at a time.
    let series = flat_series(60);
    let guards = StrategyGuards {
        max_position_fraction: 0.1,
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.position = Some(PositionSnapshot {
        quantity: 10.0, // 10 x 100 = 1,000 = the whole 10% cap
        average_price: 100.0,
        unrealized_pnl_pct: 0.0,
    });

    let decision = StrategyEngine::evaluate(&strategy(vec![always_buy(1.0)], guards), &ctx);
    assert_eq!(
        decision.blocked_by,
        Some(Blocker::PositionCapReached { cap: 0.1 })
    );
    assert!(decision.order.is_none());
}

#[test]
fn a_closed_market_blocks_trading() {
    let series = flat_series(60);
    let mut ctx = context(&series);
    ctx.market_open = false;

    let decision = StrategyEngine::evaluate(
        &strategy(vec![always_buy(0.2)], StrategyGuards::default()),
        &ctx,
    );
    assert_eq!(decision.blocked_by, Some(Blocker::MarketClosed));
}

#[test]
fn a_strategy_may_opt_out_of_the_market_hours_guard() {
    let series = flat_series(60);
    let guards = StrategyGuards {
        only_when_market_open: false,
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.market_open = false;

    let decision = StrategyEngine::evaluate(&strategy(vec![always_buy(0.2)], guards), &ctx);
    assert!(decision.order.is_some(), "{decision:?}");
}

#[test]
fn the_daily_trade_limit_blocks_further_entries() {
    let series = flat_series(60);
    let guards = StrategyGuards {
        max_trades_per_day: Some(3),
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.trades_today = 3;

    let decision = StrategyEngine::evaluate(&strategy(vec![always_buy(0.2)], guards), &ctx);
    assert_eq!(
        decision.blocked_by,
        Some(Blocker::TradeLimitReached { limit: 3 })
    );
}

#[test]
fn the_daily_loss_limit_stops_the_day() {
    let series = flat_series(60);
    let guards = StrategyGuards {
        max_daily_loss_fraction: Some(0.05),
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.day_start_equity = 10_000.0;
    ctx.equity = 9_400.0; // down 6%

    let decision = StrategyEngine::evaluate(&strategy(vec![always_buy(0.2)], guards), &ctx);
    assert!(matches!(
        decision.blocked_by,
        Some(Blocker::DailyLossLimitHit { .. })
    ));
}

#[test]
fn the_risk_engine_can_veto_an_entry() {
    let series = flat_series(60);
    let mut ctx = context(&series);
    ctx.ai = Some(AiSnapshot {
        signal: SignalDirection::Buy,
        confidence: 0.7,
        expected_return: 0.02,
        regime: "bull".to_string(),
        risk_allows_trade: false,
    });

    let decision = StrategyEngine::evaluate(
        &strategy(vec![always_buy(0.2)], StrategyGuards::default()),
        &ctx,
    );
    assert_eq!(decision.blocked_by, Some(Blocker::RiskEngineVeto));
}

#[test]
fn the_risk_veto_does_not_block_an_exit() {
    // Being refused a new position must never trap the account in one.
    let series = flat_series(60);
    let mut ctx = context(&series);
    ctx.ai = Some(AiSnapshot {
        signal: SignalDirection::Sell,
        confidence: 0.7,
        expected_return: -0.02,
        regime: "bear".to_string(),
        risk_allows_trade: false,
    });
    ctx.position = Some(PositionSnapshot {
        quantity: 10.0,
        average_price: 100.0,
        unrealized_pnl_pct: 0.0,
    });

    let sell = Rule {
        name: "exit".to_string(),
        description: String::new(),
        when: Condition::Always,
        action: Action::Sell {
            sizing: Sizing::EntirePosition,
        },
        enabled: true,
    };

    let decision = StrategyEngine::evaluate(&strategy(vec![sell], StrategyGuards::default()), &ctx);
    let order = decision.order.expect("an exit must still be allowed");
    assert_eq!(order.side, TradeSide::Sell);
    assert!((order.quantity - 10.0).abs() < 1e-9);
}

// ------------------------------------------------------- protective guards

#[test]
fn the_stop_loss_fires_before_any_rule() {
    // The rule says buy more; the stop says get out. The stop wins.
    let series = flat_series(60);
    let guards = StrategyGuards {
        stop_loss_pct: Some(0.05),
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.position = Some(PositionSnapshot {
        quantity: 10.0,
        average_price: 100.0,
        unrealized_pnl_pct: -0.09,
    });

    let decision = StrategyEngine::evaluate(&strategy(vec![always_buy(0.5)], guards), &ctx);
    assert_eq!(decision.matched_rule.as_deref(), Some("stop loss"));
    assert_eq!(decision.action, Some(Action::ClosePosition));
    assert_eq!(decision.order.expect("should exit").side, TradeSide::Sell);
}

#[test]
fn the_take_profit_fires_before_any_rule() {
    let series = flat_series(60);
    let guards = StrategyGuards {
        take_profit_pct: Some(0.1),
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.position = Some(PositionSnapshot {
        quantity: 10.0,
        average_price: 100.0,
        unrealized_pnl_pct: 0.15,
    });

    let decision = StrategyEngine::evaluate(&strategy(vec![always_buy(0.5)], guards), &ctx);
    assert_eq!(decision.matched_rule.as_deref(), Some("take profit"));
}

#[test]
fn a_stop_loss_beats_even_a_closed_market() {
    // Ordering matters: an exit the account already committed to must not be
    // deferred because the venue happens to be shut.
    let series = flat_series(60);
    let guards = StrategyGuards {
        stop_loss_pct: Some(0.05),
        only_when_market_open: true,
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.market_open = false;
    ctx.position = Some(PositionSnapshot {
        quantity: 10.0,
        average_price: 100.0,
        unrealized_pnl_pct: -0.2,
    });

    let decision = StrategyEngine::evaluate(&strategy(vec![always_buy(0.5)], guards), &ctx);
    assert_eq!(decision.matched_rule.as_deref(), Some("stop loss"));
    assert!(decision.order.is_some());
}

// ------------------------------------------------------------------ sizing

#[test]
fn risk_sizing_bounds_the_loss_at_the_stop() {
    // The whole point of risk sizing: hitting the stop costs exactly the
    // budgeted fraction of equity, whatever the price happens to be.
    let series = flat_series(60);
    let rule = Rule {
        name: "risked".to_string(),
        description: String::new(),
        when: Condition::Always,
        action: Action::Buy {
            sizing: Sizing::RiskFraction {
                risk_fraction: 0.01,
                stop_loss_pct: 0.05,
            },
        },
        enabled: true,
    };
    let guards = StrategyGuards {
        max_position_fraction: 1.0,
        ..StrategyGuards::default()
    };

    let decision = StrategyEngine::evaluate(&strategy(vec![rule], guards), &context(&series));
    let order = decision.order.expect("should size a position");

    // 1% of 10,000 = 100 at risk; a 5% stop on a 100 price loses 5 per unit.
    let loss_if_stopped = order.quantity * 100.0 * 0.05;
    assert!(
        (loss_if_stopped - 100.0).abs() < 1e-6,
        "stopping out would lose {loss_if_stopped}, expected 100"
    );
}

#[test]
fn an_order_is_trimmed_to_available_cash() {
    let series = flat_series(60);
    let rule = Rule {
        name: "big".to_string(),
        description: String::new(),
        when: Condition::Always,
        action: Action::Buy {
            sizing: Sizing::Notional { amount: 50_000.0 },
        },
        enabled: true,
    };
    let guards = StrategyGuards {
        max_position_fraction: 1.0,
        ..StrategyGuards::default()
    };
    let mut ctx = context(&series);
    ctx.cash = 2_500.0;

    let decision = StrategyEngine::evaluate(&strategy(vec![rule], guards), &ctx);
    let order = decision.order.expect("should trade what it can afford");
    assert!((order.notional - 2_500.0).abs() < 1e-6, "{order:?}");
}

#[test]
fn selling_more_than_held_is_clamped_not_shorted() {
    // The engine never opens a short by accident.
    let series = flat_series(60);
    let rule = Rule {
        name: "oversell".to_string(),
        description: String::new(),
        when: Condition::Always,
        action: Action::Sell {
            sizing: Sizing::Quantity { quantity: 500.0 },
        },
        enabled: true,
    };
    let mut ctx = context(&series);
    ctx.position = Some(PositionSnapshot {
        quantity: 7.0,
        average_price: 100.0,
        unrealized_pnl_pct: 0.0,
    });

    let decision = StrategyEngine::evaluate(&strategy(vec![rule], StrategyGuards::default()), &ctx);
    let order = decision.order.expect("should sell what is held");
    assert!((order.quantity - 7.0).abs() < 1e-9, "{order:?}");
}

#[test]
fn selling_with_no_position_does_nothing() {
    let series = flat_series(60);
    let rule = Rule {
        name: "sell".to_string(),
        description: String::new(),
        when: Condition::Always,
        action: Action::Sell {
            sizing: Sizing::EntirePosition,
        },
        enabled: true,
    };

    let decision = StrategyEngine::evaluate(
        &strategy(vec![rule], StrategyGuards::default()),
        &context(&series),
    );
    assert_eq!(decision.blocked_by, Some(Blocker::NothingToTrade));
    assert!(decision.order.is_none());
}

// -------------------------------------------------------------- conditions

#[test]
fn conditions_compose_with_and_or_not() {
    let series = flat_series(60);
    let ctx = context(&series);

    let truthy = Condition::All {
        conditions: vec![Condition::Always, Condition::MarketOpen],
    };
    let falsy = Condition::All {
        conditions: vec![Condition::Always, Condition::HasPosition],
    };

    let rule = |when: Condition, name: &str| Rule {
        name: name.to_string(),
        description: String::new(),
        when,
        action: Action::Buy {
            sizing: Sizing::FractionOfCash { fraction: 0.1 },
        },
        enabled: true,
    };

    assert!(StrategyEngine::evaluate(
        &strategy(vec![rule(truthy, "and")], StrategyGuards::default()),
        &ctx
    )
    .order
    .is_some());

    assert!(StrategyEngine::evaluate(
        &strategy(
            vec![rule(falsy.clone(), "and-false")],
            StrategyGuards::default()
        ),
        &ctx
    )
    .order
    .is_none());

    assert!(StrategyEngine::evaluate(
        &strategy(
            vec![rule(
                Condition::Not {
                    condition: Box::new(falsy)
                },
                "not"
            )],
            StrategyGuards::default()
        ),
        &ctx
    )
    .order
    .is_some());
}

#[test]
fn ai_conditions_read_the_snapshot() {
    let series = flat_series(60);
    let ctx = context(&series);

    let rule = |when: Condition| {
        vec![Rule {
            name: "ai".to_string(),
            description: String::new(),
            when,
            action: Action::Buy {
                sizing: Sizing::FractionOfCash { fraction: 0.1 },
            },
            enabled: true,
        }]
    };

    // Confidence is 0.7 in the fixture.
    assert!(StrategyEngine::evaluate(
        &strategy(
            rule(Condition::AiConfidenceAtLeast { threshold: 0.6 }),
            StrategyGuards::default()
        ),
        &ctx
    )
    .order
    .is_some());

    assert!(StrategyEngine::evaluate(
        &strategy(
            rule(Condition::AiConfidenceAtLeast { threshold: 0.9 }),
            StrategyGuards::default()
        ),
        &ctx
    )
    .order
    .is_none());

    assert!(StrategyEngine::evaluate(
        &strategy(
            rule(Condition::RegimeIs {
                regimes: vec!["bull".to_string()]
            }),
            StrategyGuards::default()
        ),
        &ctx
    )
    .order
    .is_some());
}

#[test]
fn a_condition_with_no_data_is_false_rather_than_an_error() {
    // No AI snapshot at all: AI conditions simply do not fire.
    let series = flat_series(60);
    let mut ctx = context(&series);
    ctx.ai = None;
    ctx.news_sentiment = None;

    let rules = vec![Rule {
        name: "ai".to_string(),
        description: String::new(),
        when: Condition::Any {
            conditions: vec![
                Condition::AiConfidenceAtLeast { threshold: 0.1 },
                Condition::NewsSentimentAtLeast { threshold: -1.0 },
                Condition::RiskAllowsTrade,
            ],
        },
        action: Action::Buy {
            sizing: Sizing::FractionOfCash { fraction: 0.1 },
        },
        enabled: true,
    }];

    let decision = StrategyEngine::evaluate(&strategy(rules, StrategyGuards::default()), &ctx);
    assert!(decision.order.is_none());
    assert!(decision.blocked_by.is_none(), "no data is not an error");
}

#[test]
fn a_crossover_needs_the_previous_bar_to_have_been_on_the_other_side() {
    // Flat then rising: the close crosses above its own average exactly once.
    let mut prices = vec![100.0; 40];
    prices.extend([101.0, 103.0, 106.0]);
    let series = candles(&prices);

    let rules = vec![Rule {
        name: "cross".to_string(),
        description: String::new(),
        when: Condition::Crosses {
            left: Indicator::Close,
            right: Indicator::Sma { period: 20 },
            direction: aureon_strategy::CrossDirection::Above,
        },
        action: Action::Buy {
            sizing: Sizing::FractionOfCash { fraction: 0.1 },
        },
        enabled: true,
    }];

    // The cross happens on the first rising bar: before it the close equalled
    // its own flat average, and on it the close pulls ahead. That is index 40,
    // so a slice of 41 bars ends exactly on the crossing bar.
    let at_cross = &series[..41];
    let ctx = context(at_cross);
    assert!(
        StrategyEngine::evaluate(&strategy(rules.clone(), StrategyGuards::default()), &ctx)
            .order
            .is_some(),
        "the crossing bar should fire"
    );

    // A bar later it is above but no longer crossing.
    let ctx_after = EvaluationContext {
        candles: &series,
        ..context(&series)
    };
    assert!(
        StrategyEngine::evaluate(&strategy(rules, StrategyGuards::default()), &ctx_after)
            .order
            .is_none(),
        "already above is not a cross"
    );
}
