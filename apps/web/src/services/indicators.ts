/**
 * Indicator series for the chart.
 *
 * The backend computes every indicator, and the client only draws. That split
 * is deliberate: the rule engine, the screener and the chart all have to agree
 * on what "RSI(14)" is, and a second implementation in TypeScript would
 * eventually disagree with the Rust one. A rule firing on a number the chart
 * does not draw is close to impossible to debug from a screenshot.
 *
 * The wire format keeps warm-up entries as `null` rather than dropping them,
 * so a series lines up bar-for-bar with the candles. Dropping the holes would
 * shift every remaining point one bar to the left.
 */

import { apiBaseUrl } from "./endpoint";
import type { AssetClass, Timeframe } from "./trading";

/** Where a line has to be drawn. */
export type IndicatorPane = "overlay" | "oscillator";

export interface IndicatorLine {
  /** Stable identity: `sma_20`, `macd_12_26_9.signal`. */
  key: string;
  label: string;
  pane: IndicatorPane;
  /** A fixed scale, where the indicator has one, so the pane can be drawn
   *  with its reference lines before any data arrives. */
  scale?: [number, number];
  /** One entry per candle; `null` while warming up. */
  values: (number | null)[];
}

export interface FibonacciLevel {
  ratio: number;
  price: number;
  label: string;
}

export interface FibonacciLevels {
  swing_high: number;
  swing_low: number;
  upward: boolean;
  levels: FibonacciLevel[];
}

export interface IndicatorResponse {
  symbol: string;
  timeframe: string;
  /** ISO times the series line up with, oldest first. */
  timestamps: string[];
  lines: IndicatorLine[];
  fibonacci?: FibonacciLevels;
  future_cloud?: { span_a: number; span_b: number }[];
  /** Specs the backend did not recognise. */
  unknown?: string[];
}

/** One entry a user can switch on. */
export interface IndicatorChoice {
  /** The spec sent to the backend: `sma:20`, `macd:12:26:9`. */
  spec: string;
  /** Translation key under `indicators.catalog`. */
  labelKey: string;
  /** A short human label used when no translation exists. */
  fallback: string;
  pane: IndicatorPane;
}

/**
 * What the picker offers.
 *
 * Deliberately a fixed list rather than a free-text field. The endpoint
 * accepts arbitrary periods, so power users lose nothing, but a menu of
 * conventional settings is what makes the feature usable — and it keeps the
 * default periods in one place instead of scattered through the UI.
 */
export const INDICATOR_CATALOG: IndicatorChoice[] = [
  { spec: "sma:25", labelKey: "sma", fallback: "SMA(25)", pane: "overlay" },
  { spec: "sma:75", labelKey: "smaLong", fallback: "SMA(75)", pane: "overlay" },
  { spec: "ema:12", labelKey: "ema", fallback: "EMA(12)", pane: "overlay" },
  { spec: "wma:20", labelKey: "wma", fallback: "WMA(20)", pane: "overlay" },
  { spec: "bb:20:20", labelKey: "bollinger", fallback: "Bollinger(20, 2σ)", pane: "overlay" },
  { spec: "vwap", labelKey: "vwap", fallback: "VWAP", pane: "overlay" },
  { spec: "ichimoku:9:26:52", labelKey: "ichimoku", fallback: "Ichimoku", pane: "overlay" },
  { spec: "rsi:14", labelKey: "rsi", fallback: "RSI(14)", pane: "oscillator" },
  { spec: "macd:12:26:9", labelKey: "macd", fallback: "MACD(12, 26, 9)", pane: "oscillator" },
  { spec: "stoch:14:3:3", labelKey: "stochastic", fallback: "Stochastic(14, 3, 3)", pane: "oscillator" },
  { spec: "atr:14", labelKey: "atr", fallback: "ATR(14)", pane: "oscillator" },
  { spec: "adx:14", labelKey: "adx", fallback: "ADX(14)", pane: "oscillator" },
  { spec: "cci:20", labelKey: "cci", fallback: "CCI(20)", pane: "oscillator" },
  { spec: "mfi:14", labelKey: "mfi", fallback: "MFI(14)", pane: "oscillator" },
  { spec: "obv", labelKey: "obv", fallback: "OBV", pane: "oscillator" },
  { spec: "willr:14", labelKey: "williamsR", fallback: "Williams %R(14)", pane: "oscillator" },
];

/**
 * How many oscillator specs may be active at once.
 *
 * Each one gets its own pane, and past three the price chart is squeezed into
 * a strip. Overlays are not capped — they share the price scale.
 */
export const MAX_OSCILLATORS = 3;

export function fetchIndicators(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  timeframe: Timeframe;
  limit?: number;
  specs: string[];
}): Promise<IndicatorResponse> {
  const search = new URLSearchParams({
    symbol: params.symbol,
    asset_class: params.assetClass,
    timeframe: params.timeframe,
    limit: String(params.limit ?? 300),
    indicators: params.specs.join(","),
  });
  if (params.exchange) {
    search.set("exchange", params.exchange);
  }

  return apiBaseUrl().then(async (base) => {
    const response = await fetch(
      `${base}/api/v1/market/indicators?${search.toString()}`,
      { headers: { "content-type": "application/json" } },
    );
    if (!response.ok) {
      throw new Error(`Indicator request failed with ${response.status}`);
    }
    return (await response.json()) as IndicatorResponse;
  });
}

/**
 * Group lines by the pane they belong in, preserving the backend's order.
 *
 * Lines that came from one spec — MACD's three, Bollinger's three — must stay
 * together in the same pane, which is why the grouping key is the part of the
 * key before the dot rather than the whole key.
 */
export function groupByPane(lines: IndicatorLine[]): {
  overlays: IndicatorLine[];
  oscillatorGroups: IndicatorLine[][];
} {
  const overlays = lines.filter((line) => line.pane === "overlay");
  const groups = new Map<string, IndicatorLine[]>();

  lines
    .filter((line) => line.pane === "oscillator")
    .forEach((line) => {
      const groupKey = line.key.split(".")[0];
      const existing = groups.get(groupKey);
      if (existing) {
        existing.push(line);
      } else {
        groups.set(groupKey, [line]);
      }
    });

  return { overlays, oscillatorGroups: Array.from(groups.values()) };
}

/**
 * A stable colour per line.
 *
 * Hashed from the key rather than assigned by position, so switching one
 * indicator off does not recolour every line below it — which reads, at a
 * glance, as the data having changed.
 */
export function colorFor(key: string): string {
  const palette = [
    "#f0b90b",
    "#4d9de0",
    "#e15554",
    "#3bb273",
    "#b47ee5",
    "#e8871e",
    "#41b8d5",
    "#d16ba5",
  ];
  let hash = 0;
  for (let index = 0; index < key.length; index += 1) {
    hash = (hash * 31 + key.charCodeAt(index)) >>> 0;
  }
  return palette[hash % palette.length];
}
