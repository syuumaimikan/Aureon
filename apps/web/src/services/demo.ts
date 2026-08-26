/**
 * The demo run: what the user is aiming at, and who is placing the orders.
 *
 * `session` being `null` is what makes the setup screen appear, so it is a
 * real state rather than an error — a user who has not set a target yet has
 * not done anything wrong.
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

export type DemoMode = "manual" | "auto";

/**
 * How realistically a demo order fills.
 *
 * `instant` fills at the price on screen and ignores the calendar, which is
 * what makes a demo usable for learning the interface on a Sunday.
 * `realistic` waits, fills at whatever the price is by then, and queues
 * out-of-hours orders until the exchange opens.
 */
export type ExecutionMode = "instant" | "realistic";

/**
 * The id reserved for the built-in AI trader.
 *
 * Not a stored bot: auto mode has to work the moment it is turned on, and
 * requiring a hand-written bot first would make "AI mode" a setting that
 * does nothing until you have done the work it was meant to save.
 */
export const AUREON_AI_ID = "aureon-ai";

export interface AiSymbol {
  symbol: string;
  asset_class: string;
  exchange?: string | null;
}

export interface DemoSession {
  target_amount: number;
  target_date: string;
  mode: DemoMode;
  /** The balance the run began from, so progress does not reset on reload. */
  starting_equity: number;
  started_at: string;
  bot_ids: string[];
  /** What the built-in AI is allowed to trade. */
  ai_symbols: AiSymbol[];
  execution: ExecutionMode;
  execution_latency_seconds: number;
}

export interface DemoProgress {
  target_amount: number;
  current_equity: number;
  starting_equity: number;
  /** 0..1, clamped. The raw equity figures are alongside it. */
  progress: number;
  remaining_return: number;
  days_remaining: number;
  days_elapsed: number;
  /**
   * The compound daily return that would reach the target from here.
   * `null` once met or once the deadline has passed — there is no rate that
   * reaches a target in zero days.
   */
  required_daily_return: number | null;
  on_track: boolean;
  met: boolean;
  expired: boolean;
}

export interface DemoSessionResponse {
  session: DemoSession | null;
  progress: DemoProgress | null;
  base_currency: string;
  current_equity: number;
}

export function fetchDemoSession(): Promise<DemoSessionResponse> {
  return request<DemoSessionResponse>("/api/v1/demo/session");
}

export function startDemoSession(input: {
  target_amount: number;
  target_date: string;
  mode?: DemoMode;
  bot_ids?: string[];
  reset_book?: boolean;
}): Promise<DemoSessionResponse> {
  return request<DemoSessionResponse>("/api/v1/demo/session", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function setDemoMode(
  mode: DemoMode,
  botIds?: string[],
  aiSymbols?: AiSymbol[],
  execution?: ExecutionMode,
): Promise<DemoSessionResponse> {
  return request<DemoSessionResponse>("/api/v1/demo/mode", {
    method: "PUT",
    body: JSON.stringify({
      mode,
      bot_ids: botIds,
      ai_symbols: aiSymbols,
      execution,
    }),
  });
}

export function endDemoSession(): Promise<DemoSessionResponse> {
  return request<DemoSessionResponse>("/api/v1/demo/session", {
    method: "DELETE",
  });
}
