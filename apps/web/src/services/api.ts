export interface HealthStatus {
  status: string;
  name: string;
  version: string;
  environment: string;
  database_connected: boolean;
  market_data_provider: string;
  paper_trading_enabled: boolean;
  auto_sync_enabled: boolean;
  auth_enabled: boolean;
  server_time: string;
  uptime_seconds: number;
}

export interface ApiMeta {
  name: string;
  version: string;
  environment: string;
  database_connected: boolean;
  market_data_provider: string;
  paper_trading_enabled: boolean;
  auto_sync_enabled: boolean;
  auth_enabled: boolean;
  supported_asset_classes: string[];
  supported_languages: string[];
}

export interface Candle {
  timestamp: string;
  open: string;
  high: string;
  low: string;
  close: string;
  volume: string;
}

export interface CandleSnapshot {
  source: string;
  symbol: string;
  asset_class: string;
  timeframe: string;
  candle_count: number;
  candles: Candle[];
}

export interface MarketInstrument {
  id: {
    symbol: string;
    asset_class: string;
    exchange: string | null;
  };
  display_name: string;
  is_active?: boolean;
}

export interface InstrumentCatalog {
  source: string;
  count: number;
  instruments: MarketInstrument[];
}

export interface LiveQuote {
  timestamp: string;
  bid: string;
  ask: string;
  last_price: string;
  volume_24h: string | null;
}

export interface LiveQuoteSnapshot {
  source: string;
  symbol: string;
  asset_class: string;
  exchange: string | null;
  quote: LiveQuote;
}

export interface LiveQuoteBoardItem {
  symbol: string;
  asset_class: string;
  exchange: string | null;
  display_name: string;
  source: string;
  quote: LiveQuote;
}

export interface LiveQuoteBoardResponse {
  count: number;
  items: LiveQuoteBoardItem[];
}

export interface SyncJobItem {
  symbol: string;
  asset_class: string;
  stored_candles: number;
}

export interface SyncJobRecord {
  id: string;
  job_type: string;
  status: string;
  timeframe: string;
  requested_limit: number;
  requested_instruments: number;
  synced_instruments: number;
  details: SyncJobItem[];
  error_message: string | null;
  started_at: string;
  completed_at: string | null;
}

export interface SyncHistoryResponse {
  count: number;
  jobs: SyncJobRecord[];
}

export interface AnalysisRequest {
  symbol: string;
  asset_class: string;
  exchange?: string;
  timeframe: string;
  limit: number;
  horizon_minutes: number;
  model?: string;
}

export interface AnalysisRegime {
  label: string;
  [key: string]: unknown;
}

export interface AnalysisPrediction {
  signal: string;
  expected_return: number;
  confidence_score: number;
  is_tradeable: boolean;
  [key: string]: unknown;
}

export interface AnalysisRisk {
  risk_score: number;
  volatility: number;
  allow_trade: boolean;
  max_position_fraction: number;
  reason: string;
  [key: string]: unknown;
}

export interface AnalysisAllocation {
  target_cash_fraction: number;
  target_position_fraction: number;
  suggested_action: string;
  rationale: string;
  [key: string]: unknown;
}

export interface AnalysisDecision {
  regime: AnalysisRegime;
  prediction: AnalysisPrediction;
  risk: AnalysisRisk;
  allocation: AnalysisAllocation;
  [key: string]: unknown;
}

export interface AnalysisModelCandidate {
  model_key: string;
  display_name: string;
  weight: number;
  prediction: AnalysisPrediction;
}

export interface AnalysisConsensus {
  dominant_signal: string;
  agreement_score: number;
  disagreement_score: number;
  bullish_probability: number;
  neutral_probability: number;
  bearish_probability: number;
  active_models: number;
}

export interface AnalysisComparison {
  primary_model: string;
  ensemble_prediction: AnalysisPrediction;
  consensus: AnalysisConsensus;
  candidates: AnalysisModelCandidate[];
}

export interface AnalysisSignalResponse {
  source: string;
  candle_count: number;
  decision: AnalysisDecision;
  comparison: AnalysisComparison;
}

export interface AnalysisRunRecord {
  id: string;
  instrument: {
    symbol: string;
    asset_class: string;
    exchange: string | null;
  };
  timeframe: string;
  horizon_minutes: number;
  candle_count: number;
  source: string;
  decision: AnalysisDecision;
  created_at: string;
}

export interface AnalysisHistoryResponse {
  count: number;
  runs: AnalysisRunRecord[];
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
}

export interface BacktestRunResponse {
  source: string;
  candle_count: number;
  model: string;
  result: BacktestResult;
}

export interface BacktestRunRecord {
  id: string;
  instrument: {
    symbol: string;
    asset_class: string;
    exchange: string | null;
  };
  timeframe: string;
  horizon_minutes: number;
  candle_count: number;
  source: string;
  result: BacktestResult;
  created_at: string;
}

export interface BacktestHistoryResponse {
  count: number;
  runs: BacktestRunRecord[];
}

export interface BacktestLeaderboardEntry {
  rank: number;
  instrument: {
    symbol: string;
    asset_class: string;
    exchange: string | null;
  };
  display_name: string;
  source: string;
  model: string;
  candle_count: number;
  benchmark_return: number;
  excess_return: number;
  score: number;
  result: BacktestResult;
}

export interface BacktestLeaderboardResponse {
  generated_at: string;
  sort_by: string;
  model: string;
  count: number;
  items: BacktestLeaderboardEntry[];
}

export interface BacktestModelResult {
  model_key: string;
  display_name: string;
  benchmark_return: number;
  excess_return: number;
  score: number;
  result: BacktestResult;
}

export interface BacktestModelComparisonResponse {
  source: string;
  candle_count: number;
  comparison: {
    winner_model_key: string;
    winner_score: number;
    models: BacktestModelResult[];
  };
}

export interface BacktestModelLeaderboardEntry {
  rank: number;
  instrument: {
    symbol: string;
    asset_class: string;
    exchange: string | null;
  };
  display_name: string;
  source: string;
  candle_count: number;
  model: string;
  benchmark_return: number;
  excess_return: number;
  score: number;
  result: BacktestResult;
}

export interface BacktestModelLeaderboardResponse {
  generated_at: string;
  sort_by: string;
  count: number;
  items: BacktestModelLeaderboardEntry[];
}

export interface PaperEquityPoint {
  timestamp: string;
  equity: number;
  cash: number;
  invested_value: number;
}

export interface PaperTradingState {
  cash: number;
  realized_pnl: number;
  unrealized_pnl: number;
  total_equity: number;
  last_mark_price: number | null;
  positions: unknown[];
  orders: unknown[];
  equity_history: PaperEquityPoint[];
}

export interface PaperTradeRunRecord {
  id: string;
  account_id: string;
  instrument: {
    symbol: string;
    asset_class: string;
    exchange: string | null;
  };
  timeframe: string;
  horizon_minutes: number;
  candle_count: number;
  source: string;
  decision: AnalysisDecision;
  account_snapshot: PaperTradingState;
  created_at: string;
}

export interface PaperTradeHistoryResponse {
  count: number;
  runs: PaperTradeRunRecord[];
}

const API_BASE_URL =
  import.meta.env.VITE_API_URL || "http://localhost:8080/api/v1";

const DEFAULT_ANALYSIS_REQUEST: AnalysisRequest = {
  symbol: "BTCUSD",
  asset_class: "crypto",
  timeframe: "m5",
  limit: 64,
  horizon_minutes: 60,
};

async function parseJsonResponse<T>(response: Response): Promise<T> {
  if (!response.ok) {
    throw new Error(`HTTP error! status: ${response.status}`);
  }

  return response.json() as Promise<T>;
}

async function postJsonResponse<T, TBody>(
  path: string,
  body: TBody,
): Promise<T> {
  const response = await fetch(`${API_BASE_URL}${path}`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
    },
    body: JSON.stringify(body),
  });

  return parseJsonResponse<T>(response);
}

export async function fetchHealth(): Promise<HealthStatus> {
  const response = await fetch(`${API_BASE_URL}/health`);
  return parseJsonResponse<HealthStatus>(response);
}

export async function fetchMeta(): Promise<ApiMeta> {
  const response = await fetch(`${API_BASE_URL}/meta`);
  return parseJsonResponse<ApiMeta>(response);
}

export async function fetchSampleCandles(): Promise<CandleSnapshot> {
  const params = new URLSearchParams({
    symbol: "BTCUSD",
    asset_class: "crypto",
    timeframe: "m5",
    limit: "12",
  });

  const response = await fetch(`${API_BASE_URL}/market/candles?${params}`);
  return parseJsonResponse<CandleSnapshot>(response);
}

export async function fetchInstrumentCatalog(): Promise<InstrumentCatalog> {
  const response = await fetch(`${API_BASE_URL}/market/instruments`);
  return parseJsonResponse<InstrumentCatalog>(response);
}

export async function fetchLiveQuote(
  symbol: string,
  assetClass: string,
  exchange?: string,
): Promise<LiveQuoteSnapshot> {
  const params = new URLSearchParams({
    symbol,
    asset_class: assetClass,
  });
  if (exchange) {
    params.set("exchange", exchange);
  }
  const response = await fetch(`${API_BASE_URL}/market/quote?${params}`);
  return parseJsonResponse<LiveQuoteSnapshot>(response);
}

export async function fetchLiveStockBoard(): Promise<LiveQuoteBoardResponse> {
  const params = new URLSearchParams({
    asset_class: "stock",
    limit: "8",
  });
  const response = await fetch(`${API_BASE_URL}/market/quotes?${params}`);
  return parseJsonResponse<LiveQuoteBoardResponse>(response);
}

export async function fetchSyncHistory(): Promise<SyncHistoryResponse> {
  const response = await fetch(`${API_BASE_URL}/market/sync/history?limit=5`);
  return parseJsonResponse<SyncHistoryResponse>(response);
}

export async function fetchAnalysisSignal(
  request: AnalysisRequest = DEFAULT_ANALYSIS_REQUEST,
): Promise<AnalysisSignalResponse> {
  return postJsonResponse<AnalysisSignalResponse, AnalysisRequest>(
    "/analysis/signal",
    request,
  );
}

export async function fetchAnalysisPreview(
  request: AnalysisRequest = DEFAULT_ANALYSIS_REQUEST,
): Promise<AnalysisSignalResponse> {
  const params = new URLSearchParams({
    symbol: request.symbol,
    asset_class: request.asset_class,
    timeframe: request.timeframe,
    limit: String(request.limit),
    horizon_minutes: String(request.horizon_minutes),
  });
  if (request.model) {
    params.set("model", request.model);
  }
  if (request.exchange) {
    params.set("exchange", request.exchange);
  }
  const response = await fetch(`${API_BASE_URL}/analysis/preview?${params}`);
  return parseJsonResponse<AnalysisSignalResponse>(response);
}

export async function fetchAnalysisHistory(): Promise<AnalysisHistoryResponse> {
  const response = await fetch(`${API_BASE_URL}/analysis/history?limit=5`);
  return parseJsonResponse<AnalysisHistoryResponse>(response);
}

export async function fetchBacktestRun(
  request: AnalysisRequest = DEFAULT_ANALYSIS_REQUEST,
): Promise<BacktestRunResponse> {
  return postJsonResponse<BacktestRunResponse, AnalysisRequest>(
    "/backtests/run",
    request,
  );
}

export async function fetchBacktestPreview(
  request: AnalysisRequest = DEFAULT_ANALYSIS_REQUEST,
): Promise<BacktestRunResponse> {
  const params = new URLSearchParams({
    symbol: request.symbol,
    asset_class: request.asset_class,
    timeframe: request.timeframe,
    limit: String(request.limit),
    horizon_minutes: String(request.horizon_minutes),
  });
  if (request.model) {
    params.set("model", request.model);
  }
  if (request.exchange) {
    params.set("exchange", request.exchange);
  }
  const response = await fetch(`${API_BASE_URL}/backtests/preview?${params}`);
  return parseJsonResponse<BacktestRunResponse>(response);
}

export async function fetchBacktestHistory(): Promise<BacktestHistoryResponse> {
  const response = await fetch(`${API_BASE_URL}/backtests/history?limit=5`);
  return parseJsonResponse<BacktestHistoryResponse>(response);
}

export async function fetchBacktestLeaderboard(): Promise<BacktestLeaderboardResponse> {
  const params = new URLSearchParams({
    asset_class: "stock",
    timeframe: "d1",
    limit: "90",
    max_symbols: "6",
    sort_by: "score",
    model: "ensemble-v1",
  });
  const response = await fetch(
    `${API_BASE_URL}/backtests/leaderboard?${params}`,
  );
  return parseJsonResponse<BacktestLeaderboardResponse>(response);
}

export async function fetchBacktestModelComparison(): Promise<BacktestModelComparisonResponse> {
  const params = new URLSearchParams({
    symbol: "AAPL",
    asset_class: "stock",
    exchange: "NASDAQ",
    timeframe: "d1",
    limit: "90",
    horizon_minutes: "1440",
  });
  const response = await fetch(
    `${API_BASE_URL}/backtests/model-compare?${params}`,
  );
  return parseJsonResponse<BacktestModelComparisonResponse>(response);
}

export async function fetchBacktestModelLeaderboard(): Promise<BacktestModelLeaderboardResponse> {
  const params = new URLSearchParams({
    asset_class: "stock",
    timeframe: "d1",
    limit: "90",
    max_symbols: "4",
    sort_by: "score",
  });
  const response = await fetch(
    `${API_BASE_URL}/backtests/model-leaderboard?${params}`,
  );
  return parseJsonResponse<BacktestModelLeaderboardResponse>(response);
}

export async function fetchPaperTradingState(): Promise<PaperTradingState> {
  const response = await fetch(`${API_BASE_URL}/paper-trading/state`);
  return parseJsonResponse<PaperTradingState>(response);
}

export async function fetchPaperTradeHistory(): Promise<PaperTradeHistoryResponse> {
  const response = await fetch(`${API_BASE_URL}/paper-trading/history?limit=5`);
  return parseJsonResponse<PaperTradeHistoryResponse>(response);
}
