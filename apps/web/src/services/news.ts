/**
 * The market wire.
 *
 * Distinct from the per-symbol briefing in `trading.ts`: this is the general
 * feed a trader leaves open, and the filtering that makes it usable happens on
 * the server so it behaves the same here, on mobile, and offline.
 */

import { apiBaseUrl } from "./endpoint";
import type { NewsItem } from "./trading";

const TOKEN_KEY = "aureon.session-token";

export interface RegionOption {
  id: string;
  label: string;
  /** Which language this region's headlines arrive in. */
  language: string;
}

export interface NewsWireResponse {
  count: number;
  live: boolean;
  /** The regions actually fetched — the server picks when none were asked for. */
  regions: string[];
  /** How many items existed before filtering, so "no results" is explicable. */
  total_before_filter: number;
  items: NewsItem[];
  available_regions: RegionOption[];
}

export interface WireFilters {
  regions?: string[];
  symbols?: string[];
  events?: string[];
  sentiments?: string[];
  favorites?: boolean;
  query?: string;
  minImpact?: number;
  maxAgeHours?: number;
  limit?: number;
}

export async function fetchNewsWire(
  filters: WireFilters = {},
): Promise<NewsWireResponse> {
  const params = new URLSearchParams();
  if (filters.regions?.length) params.set("regions", filters.regions.join(","));
  if (filters.symbols?.length) params.set("symbols", filters.symbols.join(","));
  if (filters.events?.length) params.set("events", filters.events.join(","));
  if (filters.sentiments?.length)
    params.set("sentiments", filters.sentiments.join(","));
  if (filters.favorites) params.set("favorites", "true");
  if (filters.query?.trim()) params.set("query", filters.query.trim());
  if (filters.minImpact != null) params.set("min_impact", String(filters.minImpact));
  if (filters.maxAgeHours != null)
    params.set("max_age_hours", String(filters.maxAgeHours));
  if (filters.limit != null) params.set("limit", String(filters.limit));

  const base = await apiBaseUrl();
  const headers: Record<string, string> = {};

  // Optional: the wire is public, but a signed-in caller gets their favourites
  // used as the default region set and as the ★ filter.
  const token = localStorage.getItem(TOKEN_KEY);
  if (token) headers.authorization = `Bearer ${token}`;

  const response = await fetch(`${base}/api/v1/news/wire?${params}`, { headers });
  if (!response.ok) {
    throw new Error(`news wire request failed with ${response.status}`);
  }
  return (await response.json()) as NewsWireResponse;
}

/**
 * An article, as an attributed excerpt.
 *
 * Never the whole page — see `aureon_news::article` for why, and for the
 * server-side request forgery guard that decides which links are fetched.
 */
export interface Article {
  url: string;
  source: string;
  title?: string | null;
  /** Capped. `truncated` says whether there was more. */
  excerpt: string;
  truncated: boolean;
  fetched_at: string;
}

export async function readArticle(
  url: string,
  source: string,
): Promise<Article> {
  const base = await apiBaseUrl();
  const query = new URLSearchParams({ url, source });

  const response = await fetch(`${base}/api/v1/news/article?${query}`);
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new Error(body?.message ?? `Request failed with ${response.status}`);
  }
  return (await response.json()) as Article;
}
