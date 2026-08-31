/**
 * The indicator selection, and the series that go with it.
 *
 * The selection is per-browser rather than per-account: it is a way of looking
 * at a chart, not a statement about a portfolio, and a user switching machines
 * would rather have their layout than their overlays follow them. It survives
 * a reload, which is what actually matters.
 *
 * The fetch is deliberately not tied to the quote stream. Indicators change
 * when a bar closes, not when a tick arrives, so recomputing them on every
 * push would be several requests a second for a line that would not move.
 */

import { useCallback, useEffect, useRef, useState } from "react";

import {
  fetchIndicators,
  INDICATOR_CATALOG,
  MAX_OSCILLATORS,
  type IndicatorResponse,
} from "../services/indicators";
import type { AssetClass, Timeframe } from "../services/trading";

const STORAGE_KEY = "aureon.chart-indicators";

function loadSelection(): string[] {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    // Filtered against the catalog: a spec left over from an older build
    // would otherwise be sent to an endpoint that no longer knows it.
    const known = new Set(INDICATOR_CATALOG.map((entry) => entry.spec));
    return parsed.filter(
      (value): value is string => typeof value === "string" && known.has(value),
    );
  } catch {
    // Private browsing and some WebViews throw on localStorage access.
    return [];
  }
}

function saveSelection(specs: string[]): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(specs));
  } catch {
    // Not being able to remember the selection is not worth failing over.
  }
}

export interface UseIndicators {
  selected: string[];
  toggle: (spec: string) => void;
  clear: () => void;
  data: IndicatorResponse | null;
  loading: boolean;
  error: string | null;
  /** True when another oscillator would exceed the pane budget. */
  oscillatorsFull: boolean;
}

export function useIndicators(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  timeframe: Timeframe;
  limit?: number;
}): UseIndicators {
  const [selected, setSelected] = useState<string[]>(loadSelection);
  const [data, setData] = useState<IndicatorResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Bumped on every request so a slow response for an old symbol cannot
  // overwrite a fast one for the current symbol.
  const requestRef = useRef(0);

  const { symbol, assetClass, exchange, timeframe, limit } = params;

  useEffect(() => {
    if (selected.length === 0 || !symbol) {
      setData(null);
      setError(null);
      return;
    }

    const request = requestRef.current + 1;
    requestRef.current = request;
    setLoading(true);

    fetchIndicators({
      symbol,
      assetClass,
      exchange,
      timeframe,
      limit,
      specs: selected,
    })
      .then((response) => {
        if (requestRef.current !== request) return;
        setData(response);
        setError(null);
      })
      .catch((cause: unknown) => {
        if (requestRef.current !== request) return;
        // The chart keeps its price series either way; only the overlays go.
        setData(null);
        setError(cause instanceof Error ? cause.message : String(cause));
      })
      .finally(() => {
        if (requestRef.current === request) setLoading(false);
      });
  }, [symbol, assetClass, exchange, timeframe, limit, selected]);

  const toggle = useCallback((spec: string) => {
    setSelected((current) => {
      if (current.includes(spec)) {
        const next = current.filter((entry) => entry !== spec);
        saveSelection(next);
        return next;
      }

      // Each oscillator claims a pane; past the budget the price chart is a
      // strip. Overlays share the price scale and are not capped.
      const choice = INDICATOR_CATALOG.find((entry) => entry.spec === spec);
      if (choice?.pane === "oscillator" && countOscillators(current) >= MAX_OSCILLATORS) {
        return current;
      }

      const next = [...current, spec];
      saveSelection(next);
      return next;
    });
  }, []);

  const clear = useCallback(() => {
    setSelected([]);
    saveSelection([]);
  }, []);

  return {
    selected,
    toggle,
    clear,
    data,
    loading,
    error,
    oscillatorsFull: countOscillators(selected) >= MAX_OSCILLATORS,
  };
}

function countOscillators(specs: string[]): number {
  return specs.filter(
    (spec) =>
      INDICATOR_CATALOG.find((entry) => entry.spec === spec)?.pane ===
      "oscillator",
  ).length;
}
