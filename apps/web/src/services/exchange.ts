/**
 * Connecting an exchange account, and syncing its history.
 *
 * A secret travels one way only. It is sent once, on `connect`, and no
 * response type here has a field to carry one back — the server builds its
 * replies from a summary that has no secret field at all.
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

export interface Venue {
  id: string;
  label: string;
  needs_passphrase: boolean;
  /** Where the user goes to make a read-only key. */
  key_help_url: string;
}

export interface Connection {
  exchange: string;
  label: string;
  /** Masked. Enough to tell two connections apart, useless on its own. */
  key_preview: string;
  permissions: string | null;
  last_synced_at: string | null;
  created_at: string;
}

export interface SyncResult {
  exchange: string;
  label: string;
  /** Rows the exchange returned. */
  fetched: number;
  /**
   * Rows that were not already held. Lower than `fetched` is deduplication
   * working, not an error — the same trade imported from a CSV and synced
   * from the API is one row, because ids are derived from content.
   */
  added: number;
  /** Entries the connector could not read, described rather than dropped. */
  skipped: string[];
  through: string | null;
}

export function listVenues(): Promise<Venue[]> {
  return request<Venue[]>("/api/v1/exchanges");
}

export function listConnections(): Promise<Connection[]> {
  return request<Connection[]>("/api/v1/exchanges/connections");
}

export function connectExchange(input: {
  exchange: string;
  label?: string;
  key: string;
  secret: string;
  passphrase?: string;
}): Promise<Connection> {
  return request<Connection>("/api/v1/exchanges/connections", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function disconnectExchange(
  exchange: string,
  label: string,
): Promise<{ disconnected: boolean; transactions_kept: boolean }> {
  return request(
    `/api/v1/exchanges/connections/${encodeURIComponent(exchange)}/${encodeURIComponent(label)}`,
    { method: "DELETE" },
  );
}

export function syncExchange(exchange: string, label: string): Promise<SyncResult> {
  return request<SyncResult>(
    `/api/v1/exchanges/connections/${encodeURIComponent(exchange)}/${encodeURIComponent(label)}/sync`,
    { method: "POST" },
  );
}
