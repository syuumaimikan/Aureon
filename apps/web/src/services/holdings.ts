/**
 * The real book: what the user owns, and what it paid them.
 *
 * Separate from the paper account throughout, so no screen can show a
 * practice balance where a real one belongs.
 */

import { apiBaseUrl } from "./endpoint";

const TOKEN_KEY = "aureon.session-token";

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const base = await apiBaseUrl();
  const token = localStorage.getItem(TOKEN_KEY);

  const response = await fetch(`${base}${path}`, {
    ...init,
    headers: {
      "content-type": "application/json",
      ...(token ? { authorization: `Bearer ${token}` } : {}),
      ...((init.headers as Record<string, string>) ?? {}),
    },
  });

  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new Error(body?.message ?? `Request failed with ${response.status}`);
  }
  return (await response.json()) as T;
}

/** Where a holding's figures came from. */
export type HoldingSource = "manual" | "exchange" | "broker";

export interface Holding {
  id: string;
  symbol: string;
  asset_class: string;
  exchange?: string | null;
  quantity: number;
  average_price: number;
  /** What `average_price` is expressed in, which need not be the book's. */
  currency: string;
  acquired_at: string;
  source: HoldingSource;
  note?: string;
  updated_at: string;
}

export interface Dividend {
  id: string;
  symbol: string;
  /** Gross, before tax withheld. The net is always derived. */
  amount: number;
  tax_withheld: number;
  currency: string;
  paid_at: string;
  note?: string;
}

export interface ValuedHolding {
  holding: Holding;
  /** `null` when no price could be fetched — not zero, which would read as worthless. */
  mark_price: number | null;
  market_value: number | null;
  cost_basis: number;
  unrealized_pnl: number | null;
  unrealized_pnl_pct: number | null;
  dividends_received: number;
}

export interface RealPortfolio {
  base_currency: string;
  holdings: ValuedHolding[];
  total_cost: number;
  total_value: number;
  total_unrealized_pnl: number;
  total_dividends: number;
  /** Named rather than silently dropped from the totals. */
  unpriced: string[];
  dividends: Dividend[];
}

export function fetchHoldings(): Promise<Holding[]> {
  return request<Holding[]>("/api/v1/holdings");
}

export function saveHolding(input: {
  id?: string;
  symbol: string;
  asset_class?: string;
  exchange?: string | null;
  quantity: number;
  average_price: number;
  currency?: string;
  acquired_at: string;
  note?: string;
}): Promise<Holding> {
  return request<Holding>("/api/v1/holdings", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function deleteHolding(id: string): Promise<{ deleted: boolean }> {
  return request(`/api/v1/holdings/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export function fetchRealPortfolio(): Promise<RealPortfolio> {
  return request<RealPortfolio>("/api/v1/holdings/portfolio");
}

export function fetchDividends(): Promise<Dividend[]> {
  return request<Dividend[]>("/api/v1/dividends");
}

export function saveDividend(input: {
  id?: string;
  symbol: string;
  amount: number;
  tax_withheld?: number;
  currency: string;
  paid_at: string;
  note?: string;
}): Promise<Dividend> {
  return request<Dividend>("/api/v1/dividends", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function deleteDividend(id: string): Promise<{ deleted: boolean }> {
  return request(`/api/v1/dividends/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}
