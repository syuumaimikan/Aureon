/**
 * The screener and the scanner.
 *
 * One module because they answer the same shape of question from opposite
 * directions. The screener filters on criteria the user typed; the scanner
 * surfaces whatever is statistically unusual without being asked. Both return
 * a row per instrument carrying the same metric set.
 *
 * A scanner result is an observation, not a suggestion. The backend restates
 * that on every response and the panel shows it, because a ranked board of
 * companies reads as a list of picks unless it says plainly that it is not.
 */

import { apiBaseUrl } from "./endpoint";
import type { Timeframe } from "./trading";

/** Every metric a screen can filter or sort on. */
export interface InstrumentMetrics {
  last_price: number;
  change_1: number | null;
  change_5: number | null;
  change_20: number | null;
  volume: number;
  relative_volume: number | null;
  volatility: number | null;
  atr_percent: number | null;
  rsi: number | null;
  mfi: number | null;
  adx: number | null;
  sma_distance: number | null;
  band_position: number | null;
  macd_histogram: number | null;
  return_z_score: number | null;
  drawdown: number | null;
  observations: number;
}

export interface ScreenerRow {
  symbol: string;
  asset_class: string;
  exchange: string | null;
  display_name: string;
  display_name_ja: string;
  sector: string | null;
  metrics: InstrumentMetrics;
}

export interface ScreenerResponse {
  timeframe: string;
  examined: number;
  matched: number;
  /** The criteria as the server understood them. */
  criteria: string[];
  rows: ScreenerRow[];
  /** Instruments whose data could not be fetched — shown, not swallowed. */
  unavailable?: string[];
  fields: string[];
}

export type SignalKind =
  | "unusual_volume"
  | "high_volatility"
  | "strong_momentum"
  | "price_anomaly"
  | "band_breakout"
  | "oversold_extreme"
  | "overbought_extreme"
  | "deep_drawdown"
  | "correlation_break";

export interface ScanSignal {
  kind: SignalKind;
  /** 0–1, for ranking. Not a probability of anything. */
  severity: number;
  /** The figure that triggered it. */
  measurement: number;
  unit: string;
}

export interface ScannerRow extends ScreenerRow {
  severity: number;
  signals: ScanSignal[];
}

export interface ScannerResponse {
  timeframe: string;
  examined: number;
  benchmark?: string;
  rows: ScannerRow[];
  unavailable?: string[];
  disclaimer: string;
}

/** A ready-made screen, so the panel is useful before anyone types anything. */
export interface ScreenPreset {
  id: string;
  /** `field:comparison:value` specs, comma-separated. */
  filters: string;
  sortBy: string;
  ascending: boolean;
}

/**
 * The presets offered.
 *
 * Each is a description of a market condition, not a strategy: "oversold with
 * heavy volume" says what the numbers are doing, and says nothing about what
 * to do about it. That distinction is the reason none of them is named after
 * a trade.
 */
export const SCREEN_PRESETS: ScreenPreset[] = [
  {
    id: "oversold",
    filters: "rsi:lt:35,relative_volume:gt:1.2",
    sortBy: "rsi",
    ascending: true,
  },
  {
    id: "overbought",
    filters: "rsi:gt:70",
    sortBy: "rsi",
    ascending: false,
  },
  {
    id: "volumeSurge",
    filters: "relative_volume:gt:2",
    sortBy: "relative_volume",
    ascending: false,
  },
  {
    id: "trending",
    filters: "adx:gt:25,change_20:gt:0.05",
    sortBy: "change_20",
    ascending: false,
  },
  {
    id: "volatile",
    filters: "volatility:gt:0.4",
    sortBy: "volatility",
    ascending: false,
  },
  {
    id: "drawdown",
    filters: "drawdown:lt:-0.2",
    sortBy: "drawdown",
    ascending: true,
  },
];

async function get<T>(path: string): Promise<T> {
  const base = await apiBaseUrl();
  const response = await fetch(`${base}${path}`, {
    headers: { "content-type": "application/json" },
  });
  if (!response.ok) {
    let message = `Request failed with ${response.status}`;
    try {
      const body = (await response.json()) as { message?: string };
      if (body.message) message = body.message;
    } catch {
      // Keep the status-derived message.
    }
    throw new Error(message);
  }
  return (await response.json()) as T;
}

function params(values: Record<string, string | number | boolean | undefined>) {
  const search = new URLSearchParams();
  Object.entries(values).forEach(([key, value]) => {
    if (value !== undefined && value !== "") search.set(key, String(value));
  });
  return search.toString();
}

export function runScreen(request: {
  venue?: string;
  sector?: string;
  timeframe: Timeframe;
  filters: string;
  sortBy?: string;
  ascending?: boolean;
  limit?: number;
  universe?: number;
}): Promise<ScreenerResponse> {
  return get(
    `/api/v1/screener?${params({
      venue: request.venue,
      sector: request.sector,
      timeframe: request.timeframe,
      filters: request.filters,
      sort_by: request.sortBy,
      ascending: request.ascending ?? false,
      limit: request.limit ?? 40,
      universe: request.universe ?? 60,
    })}`,
  );
}

export function runScan(request: {
  venue?: string;
  sector?: string;
  timeframe: Timeframe;
  limit?: number;
  universe?: number;
  benchmark?: string;
}): Promise<ScannerResponse> {
  return get(
    `/api/v1/scanner?${params({
      venue: request.venue,
      sector: request.sector,
      timeframe: request.timeframe,
      limit: request.limit ?? 40,
      universe: request.universe ?? 60,
      benchmark: request.benchmark,
    })}`,
  );
}

/** Format a fraction as a percentage, or an em dash when it is missing. */
export function asPercent(
  value: number | null | undefined,
  locale: string,
  digits = 2,
): string {
  if (value === null || value === undefined || !Number.isFinite(value)) {
    return "—";
  }
  return `${(value * 100).toLocaleString(locale, {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  })}%`;
}

/** Format a plain number, or an em dash when it is missing. */
export function asNumber(
  value: number | null | undefined,
  locale: string,
  digits = 1,
): string {
  if (value === null || value === undefined || !Number.isFinite(value)) {
    return "—";
  }
  return value.toLocaleString(locale, {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  });
}
