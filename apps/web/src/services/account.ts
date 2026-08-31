/**
 * Account, favourites, watchlist, alerts, bots, goals.
 *
 * The bearer token is held in `localStorage` so a reload does not sign the
 * user out. That is the standard trade-off for a browser client: it survives
 * a refresh, at the cost of being readable by script running on the page. The
 * server-side session is what actually authorises anything, and it can be
 * revoked from any other device.
 */

import { apiBaseUrl } from "./endpoint";
import type { Strategy } from "./strategy";

const TOKEN_KEY = "aureon.session-token";

export interface InstrumentRef {
  symbol: string;
  asset_class: string;
  exchange?: string | null;
}

export interface AlertSettings {
  price_move_threshold: number;
  lookback_bars: number;
  forecast_move_threshold: number;
  min_forecast_confidence: number;
  notify_on_price_move: boolean;
  notify_on_forecast: boolean;
  cooldown_minutes: number;
}

export type Theme = "system" | "dark" | "light";
export type Density = "comfortable" | "compact";

/**
 * Which direction green means.
 *
 * Not a cosmetic choice: in Japan and Korea a rising price is red and a
 * falling one blue or green, the opposite of the Western convention. Showing a
 * Japanese trader a red candle for a gain is a misread, not a preference.
 */
export type PriceColors = "green_up" | "red_up" | "colorblind";

/** How the workspace is drawn. Presentation only. */
export interface Appearance {
  theme: Theme;
  density: Density;
  price_colors: PriceColors;
  /** `#rrggbb`. */
  accent: string;
  /** Panels to draw, in order. */
  panel_order: string[];
  /** Panels hidden from view. Still evaluated, simply not drawn. */
  hidden_panels: string[];
  font_size: number;
  show_forecast: boolean;
  show_volume: boolean;
  /** How the price series is drawn. */
  chart_style: ChartStyle;
}

export type ChartStyle =
  | "candles"
  | "bars"
  | "hollow_candles"
  | "heikin_ashi"
  | "renko"
  | "line"
  | "area"
  | "baseline";

export const CHART_STYLES: ChartStyle[] = [
  "candles",
  "bars",
  "hollow_candles",
  "heikin_ashi",
  "renko",
  "line",
  "area",
  "baseline",
];

export interface AccountSettings {
  /** UI language. The server validates this against its own list. */
  language: string;
  ai_watchlist_limit: number;
  ai_timeframe: string;
  alerts: AlertSettings;
  base_currency: string;
  appearance: Appearance;
}

export interface Account {
  id: string;
  email: string;
  display_name: string;
  created_at: string;
  updated_at: string;
  settings: AccountSettings;
  favorites: InstrumentRef[];
  ai_watchlist: InstrumentRef[];
}

export interface AuthResponse {
  token: string;
  account: Account;
  session_id: string;
  expires_at: string;
}

export interface SessionSummary {
  id: string;
  device_label: string;
  created_at: string;
  last_seen_at: string;
  expires_at: string;
  current: boolean;
}

export type AlertKind =
  | "price_surge"
  | "price_drop"
  | "forecast_bullish"
  | "forecast_bearish";

export type Severity = "info" | "notable" | "urgent";

export interface Alert {
  id: string;
  instrument: InstrumentRef;
  kind: AlertKind;
  severity: Severity;
  triggered_at: string;
  change: number;
  price: number;
  confidence?: number | null;
  title_en: string;
  title_ja: string;
  body_en: string;
  body_ja: string;
  read: boolean;
}

export interface ListsResponse {
  favorites: InstrumentRef[];
  ai_watchlist: InstrumentRef[];
  ai_watchlist_limit: number;
}

export interface SettingsResponse {
  settings: AccountSettings;
  dropped_from_watchlist: InstrumentRef[];
  max_ai_watchlist_limit: number;
}

export class AccountApiError extends Error {
  constructor(
    message: string,
    readonly code: string,
    readonly status: number,
  ) {
    super(message);
    this.name = "AccountApiError";
  }
}

// ------------------------------------------------------------------- token

export function storedToken(): string | null {
  try {
    return window.localStorage.getItem(TOKEN_KEY);
  } catch {
    // Private browsing and some WebViews throw on localStorage access.
    return null;
  }
}

export function storeToken(token: string | null): void {
  try {
    if (token) {
      window.localStorage.setItem(TOKEN_KEY, token);
    } else {
      window.localStorage.removeItem(TOKEN_KEY);
    }
  } catch {
    // Falling back to an in-memory session is better than failing to sign in.
  }
}

/** A label the server shows in the device list. */
function deviceLabel(): string {
  const agent = navigator.userAgent;
  if (/Android/i.test(agent)) return "Android device";
  if (/iPhone|iPad/i.test(agent)) return "iOS device";
  if (/Windows/i.test(agent)) return "Windows PC";
  if (/Macintosh/i.test(agent)) return "Mac";
  if (/Linux/i.test(agent)) return "Linux PC";
  return "Browser";
}

async function request<T>(
  path: string,
  init: RequestInit = {},
  auth = true,
): Promise<T> {
  const base = await apiBaseUrl();
  const headers: Record<string, string> = {
    "content-type": "application/json",
    "x-aureon-device": deviceLabel(),
    ...((init.headers as Record<string, string>) ?? {}),
  };

  if (auth) {
    const token = storedToken();
    if (token) {
      headers.authorization = `Bearer ${token}`;
    }
  }

  const response = await fetch(`${base}${path}`, { ...init, headers });

  if (!response.ok) {
    let body: { code?: string; message?: string } | null = null;
    try {
      body = await response.json();
    } catch {
      body = null;
    }

    // A rejected token is stale; clearing it here means the app returns to the
    // sign-in screen instead of looping on failed requests.
    if (response.status === 401 && auth) {
      storeToken(null);
    }

    throw new AccountApiError(
      body?.message ?? `Request failed with ${response.status}`,
      body?.code ?? "unknown",
      response.status,
    );
  }

  return (await response.json()) as T;
}

// -------------------------------------------------------------------- auth

export async function register(
  email: string,
  displayName: string,
  password: string,
): Promise<AuthResponse> {
  const result = await request<AuthResponse>(
    "/api/v1/auth/register",
    {
      method: "POST",
      body: JSON.stringify({
        email,
        display_name: displayName,
        password,
      }),
    },
    false,
  );
  storeToken(result.token);
  return result;
}

export async function login(
  email: string,
  password: string,
): Promise<AuthResponse> {
  const result = await request<AuthResponse>(
    "/api/v1/auth/login",
    { method: "POST", body: JSON.stringify({ email, password }) },
    false,
  );
  storeToken(result.token);
  return result;
}

export async function logout(): Promise<void> {
  try {
    await request("/api/v1/auth/logout", { method: "POST" });
  } finally {
    // Clear locally even if the call failed, so the user is not stuck signed
    // in against a server that already dropped the session.
    storeToken(null);
  }
}

export function me(): Promise<Account> {
  return request<Account>("/api/v1/auth/me");
}

export function changePassword(
  currentPassword: string,
  newPassword: string,
): Promise<AuthResponse> {
  return request<AuthResponse>("/api/v1/auth/password", {
    method: "POST",
    body: JSON.stringify({
      current_password: currentPassword,
      new_password: newPassword,
    }),
  }).then((result) => {
    // Changing a password ends every session including this one, so the
    // response carries a fresh token that must replace the old.
    storeToken(result.token);
    return result;
  });
}

export function listSessions(): Promise<{ sessions: SessionSummary[] }> {
  return request("/api/v1/auth/sessions");
}

export function revokeSession(id: string): Promise<{ ok: boolean }> {
  return request(`/api/v1/auth/sessions/${id}`, { method: "DELETE" });
}

// ---------------------------------------------------------- account data

export function getSettings(): Promise<SettingsResponse> {
  return request("/api/v1/account/settings");
}

export function updateSettings(
  settings: AccountSettings,
): Promise<SettingsResponse> {
  return request("/api/v1/account/settings", {
    method: "PUT",
    body: JSON.stringify(settings),
  });
}

export function getLists(): Promise<ListsResponse> {
  return request("/api/v1/account/lists");
}

export function addFavorite(instrument: InstrumentRef): Promise<ListsResponse> {
  return request("/api/v1/account/favorites", {
    method: "POST",
    body: JSON.stringify(instrument),
  });
}

export function removeFavorite(
  instrument: InstrumentRef,
): Promise<ListsResponse> {
  return request("/api/v1/account/favorites/remove", {
    method: "POST",
    body: JSON.stringify(instrument),
  });
}

export function addToWatchlist(
  instrument: InstrumentRef,
): Promise<ListsResponse> {
  return request("/api/v1/account/watchlist", {
    method: "POST",
    body: JSON.stringify(instrument),
  });
}

export function removeFromWatchlist(
  instrument: InstrumentRef,
): Promise<ListsResponse> {
  return request("/api/v1/account/watchlist/remove", {
    method: "POST",
    body: JSON.stringify(instrument),
  });
}

// ------------------------------------------------------------------ alerts

export function listAlerts(
  unreadOnly = false,
): Promise<{ alerts: Alert[]; unread_count: number }> {
  return request(`/api/v1/account/alerts?unread_only=${unreadOnly}`);
}

export function scanAlerts(): Promise<{
  scanned: number;
  raised: number;
  alerts: Alert[];
}> {
  return request("/api/v1/account/alerts/scan", { method: "POST" });
}

export function markAlertRead(id: string): Promise<{ ok: boolean }> {
  return request(`/api/v1/account/alerts/${id}/read`, { method: "POST" });
}

export function markAllAlertsRead(): Promise<{ ok: boolean }> {
  return request("/api/v1/account/alerts/read-all", { method: "POST" });
}

// -------------------------------------------------------- bots and goals

/**
 * A strategy as the API returns it.
 *
 * This is the whole document, not a summary: `/strategies` returns the same
 * structure the engine runs and a plugin file carries. Declaring a narrower
 * shape here would be a real hazard rather than a cosmetic one — the builder
 * reads a bot from this list and writes it back, so any field missing from
 * the type would be silently dropped on save.
 */
export type StrategySummary = Strategy;

export function listStrategies(): Promise<{
  saved: StrategySummary[];
  presets: StrategySummary[];
  signed_in: boolean;
}> {
  // Authenticated: saved bots belong to an account. The presets come back
  // either way, so this still works when nobody is signed in.
  return request("/api/v1/strategies");
}

/**
 * Check a draft without saving it.
 *
 * The server's validation, not a copy of its rules re-implemented in the
 * browser: a second implementation would eventually disagree with the one that
 * decides what is actually accepted.
 */
export function validateStrategy(strategy: unknown): Promise<{
  valid: boolean;
  issues: Array<{ field: string; message: string }>;
  required_history: number;
}> {
  return request(
    "/api/v1/strategies/validate",
    { method: "POST", body: JSON.stringify(strategy) },
    false,
  );
}

/** Dry-run a draft against live data. Places no orders. */
export function evaluateDraft(strategy: unknown): Promise<StrategyEvaluation> {
  return request("/api/v1/strategies/evaluate", {
    method: "POST",
    body: JSON.stringify(strategy),
  });
}

export function saveStrategy(strategy: unknown): Promise<StrategySummary> {
  return request("/api/v1/strategies", {
    method: "POST",
    body: JSON.stringify(strategy),
  });
}

export function deleteStrategy(id: string): Promise<{ deleted: boolean }> {
  return request(`/api/v1/strategies/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

// ----------------------------------------------------------------- plugins

/**
 * What a bundle is permitted to do, computed from its rules.
 *
 * Read from the strategy documents rather than from anything the author
 * wrote about them, so an install screen can show facts instead of claims.
 */
export interface PluginCapabilities {
  symbols: string[];
  asset_classes: string[];
  can_buy: boolean;
  can_sell: boolean;
  max_position_fraction: number;
  respects_risk_engine: boolean;
  only_when_market_open: boolean;
  without_stop_loss: string[];
}

export interface PluginManifest {
  id: string;
  name: string;
  description: string;
  author: string;
  version: string;
  format_version: number;
  tags: string[];
  homepage?: string | null;
  strategies: StrategySummary[];
}

export interface PluginReview {
  valid: boolean;
  issues: Array<{ field: string; message: string }>;
  warnings: string[];
  capabilities: PluginCapabilities;
}

export interface InstalledPlugin {
  id: string;
  name: string;
  description: string;
  author: string;
  version: string;
  tags: string[];
  homepage?: string | null;
  installed_at: string;
  strategy_ids: string[];
  capabilities: PluginCapabilities;
}

export function listPlugins(): Promise<{ installed: InstalledPlugin[] }> {
  return request("/api/v1/plugins");
}

/** Check a bundle without installing it. No side effects. */
export function reviewPlugin(manifest: unknown): Promise<PluginReview> {
  return request(
    "/api/v1/plugins/review",
    { method: "POST", body: JSON.stringify(manifest) },
    false,
  );
}

export function installPlugin(manifest: unknown): Promise<{
  plugin: InstalledPlugin;
  strategies: StrategySummary[];
  warnings: string[];
}> {
  return request("/api/v1/plugins", {
    method: "POST",
    body: JSON.stringify(manifest),
  });
}

export function uninstallPlugin(
  id: string,
): Promise<{ uninstalled: boolean; strategies_removed: number }> {
  return request(`/api/v1/plugins/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export function exportPlugin(request_body: {
  id: string;
  name: string;
  description?: string;
  version?: string;
  tags?: string[];
  strategy_ids?: string[];
}): Promise<{ manifest: PluginManifest; json: string; review: PluginReview }> {
  return request("/api/v1/plugins/export", {
    method: "POST",
    body: JSON.stringify(request_body),
  });
}

export interface StrategyEvaluation {
  strategy_id: string;
  strategy_name: string;
  symbol: string;
  price: number;
  market_open: boolean;
  candles_used: number;
  decision: {
    matched_rule: string | null;
    blocked_by: unknown;
    order: { side: string; quantity: number; notional: number } | null;
    explanation: string[];
  };
  ai: {
    signal: string;
    confidence: number;
    expected_return: number;
    regime: string;
    risk_allows_trade: boolean;
  } | null;
}

export function evaluateStrategy(id: string): Promise<StrategyEvaluation> {
  // Authenticated, because a saved bot is only visible to its owner. Presets
  // resolve for anyone, so an anonymous dry run still works.
  return request(`/api/v1/strategies/${encodeURIComponent(id)}/evaluate`);
}

export interface GoalAssessment {
  feasibility: "already_met" | "expired" | "comfortable" | "ambitious" | "unrealistic";
  current_value: number;
  target_amount: number;
  shortfall: number;
  days_remaining: number;
  required_annualized_return: number;
  required_annualized_return_with_contributions: number;
  total_planned_contributions: number;
  risk_fraction_per_trade: number;
  max_position_fraction: number;
  capped_by_risk_limits: boolean;
  summary_en: string;
  summary_ja: string;
  notes_en: string[];
  notes_ja: string[];
}

export interface GoalResponse {
  assessment: GoalAssessment;
  plan: { enabled: boolean; name: string };
  probability_of_success: number | null;
}

export function assessGoal(params: {
  name: string;
  targetAmount: number;
  deadline: string;
  monthlyContribution?: number;
  instruments: InstrumentRef[];
}): Promise<GoalResponse> {
  return request(
    "/api/v1/goals/assess",
    {
      method: "POST",
      body: JSON.stringify({
        id: `goal-${Date.now()}`,
        name: params.name,
        target_amount: params.targetAmount,
        deadline: params.deadline,
        monthly_contribution: params.monthlyContribution,
        instruments: params.instruments,
        timeframe: "d1",
      }),
    },
    false,
  );
}

export interface ProjectionResponse {
  current_value: number;
  cash: number;
  invested_value: number;
  holdings: Array<{
    symbol: string;
    market_value: number;
    annual_drift: number;
    annual_volatility: number;
    bars_used: number;
  }>;
  projection: {
    horizon_days: number;
    starting_value: number;
    total_contributions: number;
    median: number;
    p5: number;
    p25: number;
    p75: number;
    p95: number;
    probability_of_loss: number;
    median_annualized_return: number;
    timeline: Array<{
      days_ahead: number;
      p5: number;
      p25: number;
      median: number;
      p75: number;
      p95: number;
    }>;
  };
  probability_of_reaching_target: number | null;
  caveat_en: string;
  caveat_ja: string;
}

export function projectPortfolio(params: {
  years?: number;
  months?: number;
  monthlyContribution?: number;
  targetAmount?: number;
}): Promise<ProjectionResponse> {
  const search = new URLSearchParams();
  if (params.years) search.set("years", String(params.years));
  if (params.months) search.set("months", String(params.months));
  if (params.monthlyContribution) {
    search.set("monthly_contribution", String(params.monthlyContribution));
  }
  if (params.targetAmount) {
    search.set("target_amount", String(params.targetAmount));
  }
  return request(`/api/v1/portfolio/projection?${search}`, {}, false);
}
