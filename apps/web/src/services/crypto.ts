/**
 * Crypto history, cost basis, portfolio and the figures a return needs.
 *
 * Every figure here is derived on read rather than cached, because a realised
 * gain depends on the cost-basis method and a stored figure computed under the
 * other one looks authoritative and is wrong.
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

// Amounts arrive as decimal strings, not numbers: a satoshi-level quantity or
// a nine-figure yen total does not survive a float, and this is the one place
// in the app where that actually changes a reported figure.
export type Amount = string;

export interface CryptoTransaction {
  id: string;
  timestamp: string;
  kind: string;
  base_asset: string;
  base_amount: Amount;
  quote_asset?: string | null;
  quote_amount?: Amount | null;
  fee_asset?: string | null;
  fee_amount?: Amount | null;
  venue: { id: string; label: string; kind: string };
  tx_hash?: string | null;
  comment: string;
  warnings?: string[];
}

export interface Holding {
  asset: string;
  quantity: Amount;
  cost: Amount;
}

export interface Position {
  asset: string;
  quantity: Amount;
  cost: Amount;
  unit_cost: Amount;
  price?: Amount | null;
  value?: Amount | null;
  unrealized?: Amount | null;
  unrealized_pct?: Amount | null;
  weight?: Amount | null;
  note?: string | null;
}

export interface Portfolio {
  as_of: string;
  base_currency: string;
  positions: Position[];
  total_cost: Amount;
  total_value: Amount;
  total_unrealized: Amount;
  /** Assets no source could price, so a total is never quietly partial. */
  unpriced: string[];
}

export interface AssetSummary {
  asset: string;
  gain: Amount;
  proceeds: Amount;
  cost: Amount;
  disposals: number;
}

export interface VenueSummary {
  venue: string;
  gain: Amount;
  disposals: number;
}

export interface IncomeSummary {
  kind: string;
  value: Amount;
  events: number;
}

export interface AnnualReport {
  year: number;
  timezone: string;
  base_currency: string;
  method: "total_average" | "moving_average";
  method_name_ja: string;
  realized_gain: Amount;
  income: Amount;
  taxable_total: Amount;
  total_proceeds: Amount;
  total_cost: Amount;
  by_asset: AssetSummary[];
  by_venue: VenueSummary[];
  by_income_kind: IncomeSummary[];
  closing_holdings: Record<string, Holding>;
  opening_holdings: Record<string, Holding>;
  disposals: number;
  transactions_in_year: number;
  /** Non-empty means the year cannot be filed from these figures. */
  unresolved: string[];
  warnings: string[];
}

export interface LedgerSettings {
  method: "total_average" | "moving_average";
  base_currency: string;
  timezone: string;
}

export interface LedgerResult {
  settings: LedgerSettings;
  years: Array<{ report: AnnualReport; closing: Record<string, Holding> }>;
  holdings: Record<string, Holding>;
}

export interface Simulation {
  asset: string;
  quantity: Amount;
  price: Amount;
  proceeds: Amount;
  cost: Amount;
  gain: Amount;
  year_gain_before: Amount;
  year_gain_after: Amount;
  year_gain_delta: Amount;
  taxable_before: Amount;
  taxable_after: Amount;
  remaining_quantity: Amount;
  remaining_cost: Amount;
  method: string;
  /** Why this estimate is less exact than it looks. Always shown. */
  caveats: string[];
}

export interface ImportResult {
  format_id: string;
  format_label: string;
  /** The zone the file was read in — the detail most likely to be wrong. */
  timezone: string;
  imported: number;
  stored: number;
  skipped: Array<{ line: number; reason: string; raw: string }>;
  unknown_kinds: string[];
  preview: CryptoTransaction[];
  dry_run: boolean;
}

// ------------------------------------------------------------- transactions

export function listTransactions(filters: {
  year?: number;
  asset?: string;
  venue?: string;
  kind?: string;
  limit?: number;
} = {}): Promise<{
  transactions: CryptoTransaction[];
  total: number;
  venues: string[];
  assets: string[];
  years: number[];
}> {
  const params = new URLSearchParams();
  if (filters.year != null) params.set("year", String(filters.year));
  if (filters.asset) params.set("asset", filters.asset);
  if (filters.venue) params.set("venue", filters.venue);
  if (filters.kind) params.set("kind", filters.kind);
  if (filters.limit != null) params.set("limit", String(filters.limit));
  return request(`/api/v1/crypto/transactions?${params}`);
}

export function saveTransaction(input: {
  timestamp: string;
  kind: string;
  base_asset: string;
  base_amount: string;
  quote_asset?: string;
  quote_amount?: string;
  fee_asset?: string;
  fee_amount?: string;
  venue?: string;
  comment?: string;
}): Promise<CryptoTransaction> {
  return request("/api/v1/crypto/transactions", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function deleteTransaction(id: string): Promise<{ deleted: boolean }> {
  return request(`/api/v1/crypto/transactions/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

/** Undo an import by removing everything one venue contributed. */
export function deleteVenue(venue: string): Promise<{ removed: number }> {
  return request(`/api/v1/crypto/venues/${encodeURIComponent(venue)}`, {
    method: "DELETE",
  });
}

// ------------------------------------------------------------------ import

export function listFormats(): Promise<{
  formats: Array<{ id: string; label: string; timezone: string }>;
}> {
  return request("/api/v1/crypto/formats");
}

/**
 * Read a file.
 *
 * `dryRun` reads and reports without storing, which is how the import screen
 * shows what a file contains — and which time zone it was read in — before
 * anything is committed.
 */
export function importCsv(
  csv: string,
  options: { format?: string; label?: string; dryRun?: boolean } = {},
): Promise<ImportResult> {
  return request("/api/v1/crypto/import", {
    method: "POST",
    body: JSON.stringify({
      csv,
      format: options.format,
      label: options.label,
      dry_run: options.dryRun ?? false,
    }),
  });
}

// ----------------------------------------------------------------- figures

export function getLedger(): Promise<{
  result: LedgerResult;
  incomplete_years: number[];
}> {
  return request("/api/v1/crypto/ledger");
}

export function getReport(
  year: number,
  language: string,
): Promise<{ report: AnnualReport; headline: string }> {
  return request(`/api/v1/crypto/report/${year}?language=${language}`);
}

export function getPortfolio(): Promise<Portfolio> {
  return request("/api/v1/crypto/portfolio");
}

/** The URL a browser can download a year's working from. */
export async function exportUrl(year: number, kind: "realized" | "income") {
  const base = await apiBaseUrl();
  return `${base}/api/v1/crypto/report/${year}/export?kind=${kind}`;
}

// -------------------------------------------------------------- simulation

export function simulate(input: {
  asset: string;
  quantity?: string;
  proceeds?: string;
  kind?: string;
}): Promise<Simulation> {
  return request("/api/v1/crypto/simulate", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function gainCap(
  asset: string,
  cap: string,
): Promise<{
  asset: string;
  /** `null` when the cap is already exceeded — not the same as zero. */
  quantity: string | null;
  cap: string;
  already_exceeded: boolean;
}> {
  return request("/api/v1/crypto/gain-cap", {
    method: "POST",
    body: JSON.stringify({ asset, cap }),
  });
}

// ----------------------------------------------------------------- settings

export function getSettings(): Promise<{
  settings: LedgerSettings;
  methods: Array<{ id: string; name_ja: string; is_default: boolean }>;
}> {
  return request("/api/v1/crypto/settings");
}

export function updateSettings(input: {
  method: string;
  base_currency?: string;
  timezone?: string;
}): Promise<LedgerSettings> {
  return request("/api/v1/crypto/settings", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

// ------------------------------------------------------------------ prices

export function listManualPrices(): Promise<{
  prices: Array<{ asset: string; quote: string; price: Amount; note: string }>;
  /** Assets nothing can price, which block a report from totalling. */
  needed: string[];
}> {
  return request("/api/v1/crypto/prices");
}

export function setManualPrice(input: {
  asset: string;
  quote?: string;
  price: string;
  note?: string;
}) {
  return request("/api/v1/crypto/prices", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function deleteManualPrice(asset: string, quote: string) {
  return request(
    `/api/v1/crypto/prices/${encodeURIComponent(asset)}/${encodeURIComponent(quote)}`,
    { method: "DELETE" },
  );
}

// ----------------------------------------------------------------- wallets

export interface WatchedWallet {
  chain: string;
  address: string;
  label: string;
  last_scanned_at?: string | null;
  last_block?: number | null;
}

export function listWallets(): Promise<{
  wallets: WatchedWallet[];
  /** Empty when no explorer key is configured. */
  available_chains: string[];
}> {
  return request("/api/v1/crypto/wallets");
}

export function addWallet(input: {
  chain: string;
  address: string;
  label?: string;
}): Promise<WatchedWallet> {
  return request("/api/v1/crypto/wallets", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function removeWallet(chain: string, address: string) {
  return request(
    `/api/v1/crypto/wallets/${encodeURIComponent(chain)}/${encodeURIComponent(address)}`,
    { method: "DELETE" },
  );
}

export function scanWallet(
  chain: string,
  address: string,
): Promise<{
  chain: string;
  address: string;
  found: number;
  stored: number;
  /** Transactions the scanner would not classify, which need a human. */
  unclassified: string[];
  preview: CryptoTransaction[];
}> {
  return request(
    `/api/v1/crypto/wallets/${encodeURIComponent(chain)}/${encodeURIComponent(address)}/scan`,
    { method: "POST" },
  );
}

// ------------------------------------------------------------------ display

/**
 * Format a decimal-string amount for reading.
 *
 * Takes a string rather than a number because that is what the API sends, and
 * routing a nine-figure yen total or a satoshi quantity through a float is how
 * a displayed figure stops matching the filed one.
 */
export function formatAmount(value: Amount | null | undefined, locale: string): string {
  if (value == null || value === "") return "—";
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) return value;
  return new Intl.NumberFormat(locale, { maximumFractionDigits: 0 }).format(parsed);
}

/** Quantities keep their precision; a rounded one is a different quantity. */
export function formatQuantity(value: Amount | null | undefined): string {
  if (value == null || value === "") return "—";
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) return value;
  // Trailing zeros stripped, but never at the cost of significant digits.
  return parsed.toLocaleString("en-US", { maximumFractionDigits: 8 });
}
