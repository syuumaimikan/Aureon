/**
 * Client for the trading workspace endpoints.
 *
 * Kept separate from the legacy `api.ts` so the workspace has one typed
 * surface that mirrors the Rust response structs exactly. Where the backend
 * sends a `Decimal` it arrives as a JSON string, not a number — those fields
 * are typed as `string` here and converted at the point of use, so a
 * `toFixed` on a string can never slip through silently.
 */

import { apiBaseUrl, websocketUrl } from "./endpoint";

export type AssetClass =
  | "stock"
  | "crypto"
  | "etf"
  | "forex"
  | "commodity"
  | "index";

export type MarketVenue =
  | "tse"
  | "us"
  | "crypto"
  | "forex"
  | "index"
  | "commodity";

export type Timeframe = "m1" | "m5" | "m15" | "h1" | "h4" | "d1" | "w1";

export type TradingMode = "demo" | "live";

export type TradeSide = "buy" | "sell";

export interface InstrumentId {
  symbol: string;
  /** The backend serializes this SCREAMING_SNAKE_CASE. */
  asset_class: string;
  exchange: string | null;
}

export interface SymbolSearchResult {
  id: InstrumentId;
  display_name: string;
  display_name_ja: string | null;
  venue: MarketVenue;
  provider_symbol: string;
  source: "catalog" | "yahoo-finance";
  /** Absent for a live-resolved ticker: the catalog is the only classifier. */
  sector?: string | null;
}

/**
 * A forecast's full shape.
 *
 * Derived from the interval the model already published, not measured —
 * `source` says which, and a client showing a histogram should say so too.
 */
export interface ReturnDistribution {
  source: "interval_normal" | "model_quantiles";
  mean: number;
  standard_deviation: number;
  buckets: Array<{
    /** `null` means unbounded below. JSON has no infinity. */
    lower: number | null;
    /** `null` means unbounded above. */
    upper: number | null;
    probability: number;
  }>;
  thresholds: Array<{
    threshold: number;
    probability: number;
    /** P(return > threshold) when true, P(return < threshold) otherwise. */
    above: boolean;
  }>;
}

/** One term in the sum that produced the forecast. */
export interface AttributionFactor {
  kind: "model" | "news" | "consensus";
  key: string;
  label: string;
  /** Signed: negative pulled the forecast down. */
  contribution: number;
  weight?: number | null;
}

export interface Attribution {
  expected_return: number;
  ensemble_base: number;
  factors: AttributionFactor[];
  /**
   * What the factors do not account for. Non-zero means something moved the
   * forecast this decomposition cannot see, and it is shown rather than
   * folded into the largest bar.
   */
  residual: number;
  disagreement: number;
}

export interface Candle {
  timestamp: string;
  /** Decimal-as-string. */
  open: string;
  high: string;
  low: string;
  close: string;
  volume: string;
}

export interface Quote {
  timestamp: string;
  bid: string;
  ask: string;
  last_price: string;
  volume_24h: string | null;
}

export interface ForecastPoint {
  timestamp: string;
  step: number;
  median: number;
  lower_95: number;
  upper_95: number;
  lower_50: number;
  upper_50: number;
}

export interface ForecastCandle {
  timestamp: string;
  open: number;
  high: number;
  low: number;
  close: number;
}

export interface ForecastScenario {
  key: "bullish" | "base" | "bearish";
  probability: number;
  total_return: number;
  end_price: number;
  prices: number[];
}

export interface ForecastNarrative {
  summary_en: string;
  summary_ja: string;
  drivers_en: string[];
  drivers_ja: string[];
  reliability_stars: number;
}

export interface ChartForecast {
  timeframe: Timeframe;
  generated_at: string;
  anchor_price: number;
  anchor_time: string;
  horizon_steps: number;
  horizon_minutes: number;
  bar_seconds: number;
  session: "continuous" | "weekdays";
  points: ForecastPoint[];
  candles: ForecastCandle[];
  scenarios: ForecastScenario[];
  expected_return: number;
  confidence: number;
  uncertainty: number;
  bar_volatility: number;
  signal: string;
  probabilities: {
    bullish: number;
    neutral: number;
    bearish: number;
  };
  model_version: string;
  narrative: ForecastNarrative;
}

export interface RiskReport {
  volatility: number;
  var_95: number;
  cvar_95: number;
  max_drawdown: number;
  sharpe_ratio: number;
  sortino_ratio: number;
  risk_score: number;
  allow_trade: boolean;
  max_position_fraction: number;
  reason: string;
}

export interface SignalDecision {
  regime: {
    label: string;
    trend_score: number;
    volatility_score: number;
    confidence: number;
  };
  prediction: {
    signal: string;
    confidence_score: number;
    expected_return: string;
    model_version: string;
    is_tradeable: boolean;
    probabilities: {
      bullish: number;
      neutral: number;
      bearish: number;
    };
  };
  risk: RiskReport;
  allocation: {
    target_cash_fraction: number;
    target_position_fraction: number;
    suggested_action: string;
    rationale: string;
  };
  explanation: {
    summary: string;
    why: string[];
  };
}

export interface NewsSignal {
  symbol: string;
  bias: number;
  attention: number;
  confidence: number;
  headline_count: number;
  social_post_count: number;
  dominant_event: string;
  label: "positive" | "neutral" | "negative";
}

export interface NewsAdjustment {
  applied: boolean;
  base_expected_return: number;
  adjusted_expected_return: number;
  return_delta: number;
  base_confidence: number;
  adjusted_confidence: number;
  rationale: string;
}

export interface ForecastResponse {
  symbol: string;
  asset_class: string;
  exchange: string | null;
  display_name: string;
  display_name_ja: string;
  timeframe: Timeframe;
  source: string;
  model: string;
  model_note: string | null;
  candles: Candle[];
  quote: Quote | null;
  forecast: ChartForecast;
  decision: SignalDecision;
  news_signal: NewsSignal | null;
  /** Absent when the interval it derives from is unusable. */
  distribution?: ReturnDistribution | null;
  attribution: Attribution;
  news_adjustment: NewsAdjustment;
}

export interface NewsItem {
  id: string;
  published_at: string;
  source: string;
  headline: string;
  url: string | null;
  sentiment: "positive" | "neutral" | "negative";
  sentiment_score: number;
  event: string;
  impact_score: number;
  summary: string;
}

export interface SocialPost {
  id: string;
  platform: string;
  author: string | null;
  title: string;
  url: string;
  posted_at: string;
  score: number;
  comment_count: number;
  sentiment: "positive" | "neutral" | "negative";
  sentiment_score: number;
}

export interface NewsBriefing {
  symbol: string;
  generated_at: string;
  items: NewsItem[];
  social: {
    symbol: string;
    post_count: number;
    weighted_sentiment: number;
    total_engagement: number;
    bias: string;
    posts: SocialPost[];
  };
  impact: {
    net_sentiment: number;
    impact_score: number;
    item_count: number;
    dominant_event: string;
    bias: string;
    rationale: string;
  };
  signal: NewsSignal;
}

export interface PaperPosition {
  instrument: InstrumentId;
  quantity: number;
  average_price: number;
  mark_price: number;
  unrealized_pnl: number;
  unrealized_pnl_pct: number;
  market_value: number;
  opened_at: string;
  updated_at: string;
}

export interface PaperOrder {
  id: string;
  instrument: InstrumentId;
  side: TradeSide;
  order_type: string;
  quantity: number;
  mark_price: number;
  price: number;
  fee: number;
  slippage: number;
  realized_pnl: number;
  source: string;
  mode: TradingMode;
  created_at: string;
}

export interface PaperAccount {
  mode: TradingMode;
  base_currency: string;
  initial_cash: number;
  cash: number;
  realized_pnl: number;
  unrealized_pnl: number;
  total_equity: number;
  total_return: number;
  positions: PaperPosition[];
  orders: PaperOrder[];
  equity_history: Array<{
    timestamp: string;
    equity: number;
    cash: number;
    invested_value: number;
  }>;
}

export interface TradingModeInfo {
  mode: TradingMode;
  live_trading_enabled: boolean;
  paper_trading_enabled: boolean;
  available_modes: TradingMode[];
  live_unavailable_reason: string | null;
}

export interface BuiltInModel {
  key: string;
  display_name: string;
  family: string;
  description_en: string;
  description_ja: string;
}

export interface CustomModel {
  key: string;
  model_version: string;
  symbol: string;
  asset_class: string;
  timeframe: string;
  horizon_bars: number;
  trained_at: string;
  candles_used: number;
  skill_score: number;
  directional_accuracy: number;
  beats_baseline: boolean;
}

export interface ModelsResponse {
  built_in: BuiltInModel[];
  custom: CustomModel[];
  custom_model_key: string;
  model_root: string;
  train_command: string | null;
}

export interface BacktestTrade {
  entry_timestamp: string;
  exit_timestamp: string;
  entry_price: number;
  exit_price: number;
  return_pct: number;
}

export interface BacktestResult {
  decisions: number;
  trades: BacktestTrade[];
  total_return: number;
  win_rate: number;
  max_drawdown: number;
  directional_accuracy: number;
  signal_coverage: number;
  average_trade_return: number;
  profit_factor: number;
  sharpe_ratio: number;
  sortino_ratio: number;
  /** Execution costs the run was charged, in basis points. */
  fee_bps: number;
  slippage_bps: number;
}

export interface BacktestResponse {
  source: string;
  candle_count: number;
  model: string;
  result: BacktestResult;
}

export interface ArenaEquityPoint {
  timestamp: string;
  equity: number;
}

export interface ArenaEntry {
  key: string;
  display_name: string;
  rank: number;
  final_equity: number;
  total_return: number;
  max_drawdown: number;
  trades: number;
  win_rate: number;
  sharpe_ratio: number;
  is_benchmark: boolean;
  equity_curve: ArenaEquityPoint[];
}

export interface ArenaResponse {
  source: string;
  symbol: string;
  starting_capital: number;
  started_at: string;
  ended_at: string;
  candle_count: number;
  horizon_minutes: number;
  entries: ArenaEntry[];
  any_model_beat_holding: boolean;
}

export interface OrderResult {
  status: string;
  mode: TradingMode;
  /** The live price, in the instrument's own currency. */
  quote_price: number;
  /** What that price was quoted in. */
  quote_currency: string;
  /** What the account is denominated in. */
  account_currency: string;
  /**
   * The rate used. Shown rather than hidden: when these two currencies
   * differ, the balance moves by an amount the user never saw quoted, and
   * an unexplained figure on a trade receipt is indistinguishable from a bug.
   */
  fx_rate: number;
  /** `quote_price` converted — what actually moved the balance. */
  price_in_account_currency: number;
  order: PaperOrder;
  position: PaperPosition | null;
  account: PaperAccount;
}

/** The shape the API uses for its error bodies. */
interface ApiErrorBody {
  code: string;
  message: string;
}

export class ApiError extends Error {
  constructor(
    message: string,
    readonly code: string,
    readonly status: number,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const base = await apiBaseUrl();
  const response = await fetch(`${base}${path}`, {
    headers: { "content-type": "application/json" },
    ...init,
  });

  if (!response.ok) {
    // Surface the backend's own message: it explains *why* a symbol has no
    // data far better than a generic status text can.
    let body: ApiErrorBody | null = null;
    try {
      body = (await response.json()) as ApiErrorBody;
    } catch {
      body = null;
    }
    throw new ApiError(
      body?.message ?? `Request failed with ${response.status}`,
      body?.code ?? "unknown",
      response.status,
    );
  }

  return (await response.json()) as T;
}

function query(params: Record<string, string | number | boolean | undefined>) {
  const search = new URLSearchParams();
  Object.entries(params).forEach(([key, value]) => {
    if (value !== undefined && value !== "") {
      search.set(key, String(value));
    }
  });
  return search.toString();
}

/** Normalize the SCREAMING_SNAKE_CASE the backend emits for asset classes. */
export function normalizeAssetClass(value: string): AssetClass {
  return value.toLowerCase() as AssetClass;
}

export interface SymbolSearchResponse {
  query: string;
  count: number;
  results: SymbolSearchResult[];
  /**
   * Whether a live provider is answering alongside the bundled catalog.
   *
   * Surfaced so the search can say so. Without it the catalog looks like the
   * whole of what exists, and someone who does not find their ticker
   * concludes it is unsupported rather than mistyped.
   */
  live_lookup: boolean;
  catalog_size: number;
}

export function searchSymbols(
  text: string,
  options: { venue?: MarketVenue; sector?: string; limit?: number } = {},
): Promise<SymbolSearchResponse> {
  return request(
    `/api/v1/market/search?${query({
      q: text,
      venue: options.venue,
      sector: options.sector,
      limit: options.limit ?? 15,
    })}`,
  );
}

export interface SectorSummary {
  name: string;
  instrument_count: number;
}

export function fetchSectors(): Promise<SectorSummary[]> {
  return request<SectorSummary[]>("/api/v1/sectors");
}

export function fetchCatalog(venue?: MarketVenue) {
  return request<{
    total: number;
    venues: Array<{
      venue: MarketVenue;
      key: string;
      display_name: string;
      instrument_count: number;
    }>;
    instruments: Array<{
      id: InstrumentId;
      venue: MarketVenue;
      display_name: string;
      display_name_ja: string;
      sector: string | null;
    }>;
  }>(`/api/v1/market/catalog?${query({ venue })}`);
}

export function fetchForecast(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  timeframe: Timeframe;
  limit?: number;
  horizonSteps?: number;
  model?: string;
  language?: string;
  includeNews?: boolean;
}): Promise<ForecastResponse> {
  return request(
    `/api/v1/predictions/forecast?${query({
      symbol: params.symbol,
      asset_class: params.assetClass,
      exchange: params.exchange ?? undefined,
      timeframe: params.timeframe,
      limit: params.limit ?? 300,
      horizon_steps: params.horizonSteps ?? 24,
      model: params.model ?? "ensemble",
      language: params.language ?? "en",
      include_news: params.includeNews ?? true,
    })}`,
  );
}

export function fetchNewsBriefing(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  language?: string;
  limit?: number;
}): Promise<NewsBriefing> {
  return request(
    `/api/v1/news/briefing?${query({
      symbol: params.symbol,
      asset_class: params.assetClass,
      exchange: params.exchange ?? undefined,
      language: params.language ?? "en",
      limit: params.limit ?? 12,
    })}`,
  );
}

export function fetchModels(
  symbol?: string,
  timeframe?: string,
): Promise<ModelsResponse> {
  return request(`/api/v1/predictions/models?${query({ symbol, timeframe })}`);
}

export function fetchArena(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  timeframe: Timeframe;
  limit?: number;
  startingCapital?: number;
}): Promise<ArenaResponse> {
  return request(
    `/api/v1/arena?${query({
      symbol: params.symbol,
      asset_class: params.assetClass,
      exchange: params.exchange ?? undefined,
      timeframe: params.timeframe,
      limit: params.limit ?? 300,
      starting_capital: params.startingCapital,
    })}`,
  );
}

export function fetchBacktest(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  timeframe: Timeframe;
  limit?: number;
  model?: string;
}): Promise<BacktestResponse> {
  return request(
    `/api/v1/backtests/preview?${query({
      symbol: params.symbol,
      asset_class: params.assetClass,
      exchange: params.exchange ?? undefined,
      timeframe: params.timeframe,
      limit: params.limit ?? 300,
      model: params.model,
    })}`,
  );
}

export function fetchTradingMode(): Promise<TradingModeInfo> {
  return request("/api/v1/trading/mode");
}

export function fetchAccount(refresh = true): Promise<PaperAccount> {
  return request(`/api/v1/trading/account?${query({ refresh })}`);
}

export function placeOrder(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  side: TradeSide;
  quantity?: number;
  notional?: number;
  mode?: TradingMode;
}): Promise<OrderResult> {
  return request("/api/v1/trading/orders", {
    method: "POST",
    body: JSON.stringify({
      symbol: params.symbol,
      asset_class: params.assetClass,
      exchange: params.exchange ?? undefined,
      side: params.side,
      quantity: params.quantity,
      notional: params.notional,
      mode: params.mode,
    }),
  });
}

export function closePosition(params: {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  mode?: TradingMode;
}): Promise<OrderResult> {
  return request("/api/v1/trading/positions/close", {
    method: "POST",
    body: JSON.stringify({
      symbol: params.symbol,
      asset_class: params.assetClass,
      exchange: params.exchange ?? undefined,
      mode: params.mode,
    }),
  });
}

/** Websocket URL for the live quote stream. */
export function marketStreamUrl(
  subscriptions: Array<{
    symbol: string;
    assetClass: AssetClass;
    exchange?: string | null;
  }>,
): Promise<string> {
  const symbols = subscriptions
    .map((item) =>
      [item.symbol, item.assetClass, item.exchange ?? ""]
        // Keep the trailing exchange only when there is one, so "BTCUSD:crypto"
        // does not become "BTCUSD:crypto:".
        .filter((part, index) => index < 2 || part !== "")
        .join(":"),
    )
    .join(",");
  return websocketUrl("/ws/market", query({ symbols }));
}
