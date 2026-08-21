import React, { useEffect, useState } from "react";
import {
  AnalysisRequest,
  AnalysisSignalResponse,
  LiveQuoteSnapshot,
  fetchAnalysisPreview,
  fetchLiveQuote,
} from "../services/api";

interface MobileWatchlistCardProps {
  labels: {
    title: string;
    empty: string;
    signal: string;
    confidence: string;
    action: string;
    price: string;
    refresh: string;
  };
}

interface WatchlistSnapshot {
  request: AnalysisRequest;
  analysis: AnalysisSignalResponse | null;
  quote: LiveQuoteSnapshot | null;
  error: string | null;
}

const STORAGE_KEY = "aureon.mobileWatchlist";
const DEFAULT_WATCHLIST: AnalysisRequest[] = [
  { symbol: "AAPL", asset_class: "stock", exchange: "NASDAQ", timeframe: "d1", limit: 90, horizon_minutes: 1440 },
  { symbol: "7203", asset_class: "stock", exchange: "TSE", timeframe: "d1", limit: 90, horizon_minutes: 1440 },
  { symbol: "NVDA", asset_class: "stock", exchange: "NASDAQ", timeframe: "d1", limit: 90, horizon_minutes: 1440 },
];

export const MobileWatchlistCard: React.FC<MobileWatchlistCardProps> = ({ labels }) => {
  const [items, setItems] = useState<WatchlistSnapshot[]>([]);
  const [loading, setLoading] = useState(false);

  const loadRequests = (): AnalysisRequest[] => {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(DEFAULT_WATCHLIST));
      return DEFAULT_WATCHLIST;
    }

    try {
      const parsed = JSON.parse(raw) as AnalysisRequest[];
      if (!Array.isArray(parsed) || parsed.length === 0) {
        return DEFAULT_WATCHLIST;
      }
      return parsed.slice(0, 6);
    } catch {
      return DEFAULT_WATCHLIST;
    }
  };

  const refresh = async () => {
    setLoading(true);
    const requests = loadRequests();
    const next = await Promise.all(
      requests.map(async (request) => {
        try {
          const [analysis, quote] = await Promise.all([
            fetchAnalysisPreview(request),
            fetchLiveQuote(request.symbol, request.asset_class, request.exchange),
          ]);

          return {
            request,
            analysis,
            quote,
            error: null,
          } satisfies WatchlistSnapshot;
        } catch (error) {
          return {
            request,
            analysis: null,
            quote: null,
            error: error instanceof Error ? error.message : "Unknown error",
          } satisfies WatchlistSnapshot;
        }
      }),
    );

    setItems(next);
    setLoading(false);
  };

  useEffect(() => {
    void refresh();

    const handleUpdated = () => {
      void refresh();
    };

    window.addEventListener("aureon-watchlist-updated", handleUpdated);
    return () => {
      window.removeEventListener("aureon-watchlist-updated", handleUpdated);
    };
  }, []);

  return (
    <div
      style={{
        background: "#111827",
        borderRadius: "12px",
        border: "1px solid #1f2937",
        padding: "1.5rem",
        maxWidth: "450px",
      }}
    >
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
          gap: "0.75rem",
        }}
      >
        <div style={{ fontSize: "0.9rem", color: "#94a3b8" }}>{labels.title}</div>
        <button
          onClick={() => void refresh()}
          disabled={loading}
          style={{
            background: "#1e293b",
            color: "#e2e8f0",
            border: "1px solid #334155",
            borderRadius: "9999px",
            padding: "0.35rem 0.75rem",
            cursor: loading ? "wait" : "pointer",
            fontSize: "0.8rem",
          }}
        >
          {loading ? "..." : labels.refresh}
        </button>
      </div>

      <div style={{ marginTop: "1rem", display: "grid", gap: "0.75rem" }}>
        {items.length === 0 && (
          <div style={{ color: "#64748b", fontSize: "0.9rem" }}>{labels.empty}</div>
        )}

        {items.map((item) => (
          <div
            key={`${item.request.symbol}-${item.request.exchange ?? "none"}-${item.request.timeframe}`}
            style={{
              background: "#1a2234",
              borderRadius: "10px",
              padding: "0.9rem",
              border: "1px solid #243041",
            }}
          >
            <div style={{ display: "flex", justifyContent: "space-between", gap: "0.75rem" }}>
              <div>
                <div style={{ fontWeight: 700 }}>{item.request.symbol}</div>
                <div style={{ fontSize: "0.8rem", color: "#94a3b8", marginTop: "0.15rem" }}>
                  {item.request.asset_class}
                  {item.request.exchange ? ` · ${item.request.exchange}` : ""}
                  {` · ${item.request.timeframe}`}
                </div>
              </div>
              <div style={{ fontSize: "0.8rem", color: "#93c5fd" }}>
                {item.quote?.quote.last_price ?? "—"}
              </div>
            </div>

            <div
              style={{
                marginTop: "0.7rem",
                display: "grid",
                gridTemplateColumns: "1fr 1fr",
                gap: "0.5rem",
              }}
            >
              <MiniMetric label={labels.price} value={item.quote?.quote.last_price ?? "—"} />
              <MiniMetric label={labels.signal} value={item.analysis?.decision.prediction.signal ?? "—"} />
              <MiniMetric
                label={labels.confidence}
                value={
                  item.analysis
                    ? `${(item.analysis.decision.prediction.confidence_score * 100).toFixed(1)}%`
                    : "—"
                }
              />
              <MiniMetric label={labels.action} value={item.analysis?.decision.allocation.suggested_action ?? "—"} />
            </div>

            {item.error && (
              <div style={{ marginTop: "0.6rem", color: "#fca5a5", fontSize: "0.75rem" }}>
                {item.error}
              </div>
            )}
          </div>
        ))}
      </div>
    </div>
  );
};

const MiniMetric = ({ label, value }: { label: string; value: string }) => (
  <div style={{ background: "#0f172a", borderRadius: "8px", padding: "0.55rem 0.65rem" }}>
    <div style={{ fontSize: "0.7rem", color: "#64748b" }}>{label}</div>
    <div style={{ marginTop: "0.2rem", fontSize: "0.9rem", fontWeight: 600 }}>{value}</div>
  </div>
);
