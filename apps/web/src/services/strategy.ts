/**
 * The strategy document, as TypeScript.
 *
 * These mirror `aureon-strategy`'s serde representation exactly: the same JSON
 * is the bot definition, the plugin file, and what the builder below edits.
 * There is no separate compiled form, so what a user sees in the editor is
 * what the engine runs.
 */

import type { InstrumentRef } from "./account";

export type Indicator =
  | { type: "close" }
  | { type: "sma"; period: number }
  | { type: "ema"; period: number }
  | { type: "highest_high"; period: number }
  | { type: "lowest_low"; period: number }
  | { type: "rsi"; period: number }
  | { type: "volatility"; period: number }
  | { type: "constant"; value: number }
  | { type: "scaled"; of: Indicator; factor: number };

/** Indicators that take a single `period`, for the editor's dropdown. */
export const PERIOD_INDICATORS = [
  "sma",
  "ema",
  "highest_high",
  "lowest_low",
  "rsi",
  "volatility",
] as const;

export type SignalDirection = "strong_buy" | "buy" | "hold" | "sell" | "strong_sell";

export type Condition =
  | { type: "is_above"; left: Indicator; right: Indicator }
  | { type: "is_below"; left: Indicator; right: Indicator }
  | {
      type: "crosses";
      left: Indicator;
      right: Indicator;
      direction: "above" | "below";
    }
  | { type: "ai_signal_is"; signals: SignalDirection[] }
  | { type: "ai_confidence_at_least"; threshold: number }
  | { type: "ai_expected_return_at_least"; threshold: number }
  | { type: "ai_expected_return_at_most"; threshold: number }
  | { type: "risk_allows_trade" }
  | { type: "news_sentiment_at_least"; threshold: number }
  | { type: "news_sentiment_at_most"; threshold: number }
  | { type: "regime_is"; regimes: string[] }
  | { type: "has_position" }
  | { type: "no_position" }
  | { type: "position_gain_at_least"; fraction: number }
  | { type: "position_loss_at_least"; fraction: number }
  | { type: "market_open" }
  | { type: "all"; conditions: Condition[] }
  | { type: "any"; conditions: Condition[] }
  | { type: "not"; condition: Condition }
  | { type: "always" };

export type Sizing =
  | { type: "fraction_of_cash"; fraction: number }
  | { type: "fraction_of_equity"; fraction: number }
  | { type: "notional"; amount: number }
  | { type: "quantity"; quantity: number }
  | { type: "risk_fraction"; risk_fraction: number; stop_loss_pct: number }
  | { type: "entire_position" };

export type Action =
  | { type: "buy"; sizing: Sizing }
  | { type: "sell"; sizing: Sizing }
  | { type: "close_position" }
  | { type: "hold" };

export interface Rule {
  name: string;
  description: string;
  when: Condition;
  action: Action;
  enabled: boolean;
}

export interface StrategyGuards {
  max_position_fraction: number;
  stop_loss_pct?: number | null;
  take_profit_pct?: number | null;
  max_trades_per_day?: number | null;
  max_daily_loss_fraction?: number | null;
  respect_risk_engine: boolean;
  only_when_market_open: boolean;
}

export interface StrategyInstrument {
  symbol: string;
  asset_class: string;
  exchange?: string | null;
}

export interface Strategy {
  id: string;
  name: string;
  description: string;
  author: string;
  version: string;
  instruments: StrategyInstrument[];
  timeframe: string;
  rules: Rule[];
  guards: StrategyGuards;
  enabled: boolean;
}

/**
 * A new strategy, with the safe defaults already in place.
 *
 * Disabled, risk engine on, exchange hours only, and a stop loss configured —
 * the editor starts from something that cannot quietly lose an account, and
 * the user has to take each guard off deliberately.
 */
export function blankStrategy(instrument?: InstrumentRef): Strategy {
  return {
    id: "",
    name: "",
    description: "",
    author: "",
    version: "1",
    instruments: instrument
      ? [
          {
            symbol: instrument.symbol,
            asset_class: instrument.asset_class,
            exchange: instrument.exchange ?? null,
          },
        ]
      : [],
    timeframe: "h1",
    rules: [
      {
        name: "Entry",
        description: "",
        when: {
          type: "all",
          conditions: [
            { type: "no_position" },
            { type: "ai_confidence_at_least", threshold: 0.6 },
          ],
        },
        action: {
          type: "buy",
          // Risk-based sizing by default: the loss on a stopped-out trade is
          // bounded by choice rather than by luck.
          sizing: { type: "risk_fraction", risk_fraction: 0.01, stop_loss_pct: 0.05 },
        },
        enabled: true,
      },
    ],
    guards: {
      max_position_fraction: 0.25,
      stop_loss_pct: 0.08,
      take_profit_pct: null,
      max_trades_per_day: 10,
      max_daily_loss_fraction: 0.05,
      respect_risk_engine: true,
      only_when_market_open: true,
    },
    enabled: false,
  };
}

/** A blank condition of the given kind, so switching type keeps valid data. */
export function blankCondition(type: Condition["type"]): Condition {
  switch (type) {
    case "is_above":
    case "is_below":
      return { type, left: { type: "close" }, right: { type: "sma", period: 20 } };
    case "crosses":
      return {
        type,
        left: { type: "ema", period: 12 },
        right: { type: "ema", period: 26 },
        direction: "above",
      };
    case "ai_signal_is":
      return { type, signals: ["buy", "strong_buy"] };
    case "ai_confidence_at_least":
      return { type, threshold: 0.6 };
    case "ai_expected_return_at_least":
      return { type, threshold: 0.01 };
    case "ai_expected_return_at_most":
      return { type, threshold: -0.01 };
    case "news_sentiment_at_least":
      return { type, threshold: 0.2 };
    case "news_sentiment_at_most":
      return { type, threshold: -0.2 };
    case "regime_is":
      return { type, regimes: ["trending"] };
    case "position_gain_at_least":
      return { type, fraction: 0.1 };
    case "position_loss_at_least":
      return { type, fraction: 0.05 };
    case "all":
    case "any":
      return { type, conditions: [{ type: "always" }] };
    case "not":
      return { type, condition: { type: "always" } };
    default:
      return { type } as Condition;
  }
}

/** A blank sizing of the given kind. */
export function blankSizing(type: Sizing["type"]): Sizing {
  switch (type) {
    case "fraction_of_cash":
    case "fraction_of_equity":
      return { type, fraction: 0.1 };
    case "notional":
      return { type, amount: 1000 };
    case "quantity":
      return { type, quantity: 1 };
    case "risk_fraction":
      return { type, risk_fraction: 0.01, stop_loss_pct: 0.05 };
    default:
      return { type } as Sizing;
  }
}

/** Condition kinds that take no parameters. */
export const SIMPLE_CONDITIONS: Condition["type"][] = [
  "always",
  "risk_allows_trade",
  "has_position",
  "no_position",
  "market_open",
];
