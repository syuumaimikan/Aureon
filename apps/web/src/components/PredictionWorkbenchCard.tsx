import React, { useEffect, useState } from "react";
import {
  AnalysisRequest,
  AnalysisSignalResponse,
  LiveQuoteSnapshot,
  fetchAnalysisPreview,
  fetchLiveQuote,
} from "../services/api";

interface PredictionWorkbenchCardProps {
  labels: {
    title: string;
    symbol: string;
    assetClass: string;
    exchange: string;
    timeframe: string;
    horizon: string;
    run: string;
    running: string;
    source: string;
    price: string;
    signal: string;
    confidence: string;
    action: string;
    risk: string;
    presets: string;
    save: string;
    saved: string;
  };
}

const PRESETS: Array<AnalysisRequest> = [
  {
    symbol: "AAPL",
    asset_class: "stock",
    exchange: "NASDAQ",
    timeframe: "d1",
    limit: 90,
    horizon_minutes: 1440,
  },
  {
    symbol: "7203",
    asset_class: "stock",
    exchange: "TSE",
    timeframe: "d1",
    limit: 90,
    horizon_minutes: 1440,
  },
  {
    symbol: "BTCUSD",
    asset_class: "crypto",
    timeframe: "m15",
    limit: 96,
    horizon_minutes: 240,
  },
];
const WATCHLIST_STORAGE_KEY = "aureon.mobileWatchlist";

export const PredictionWorkbenchCard: React.FC<
  PredictionWorkbenchCardProps
> = ({ labels }) => {
  const [request, setRequest] = useState<AnalysisRequest>(PRESETS[0]);
  const [analysis, setAnalysis] = useState<AnalysisSignalResponse | null>(null);
  const [quote, setQuote] = useState<LiveQuoteSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const runPrediction = async (nextRequest: AnalysisRequest = request) => {
    setLoading(true);
    setError(null);
    try {
      const [analysisResult, quoteResult] = await Promise.all([
        fetchAnalysisPreview(nextRequest),
        fetchLiveQuote(
          nextRequest.symbol,
          nextRequest.asset_class,
          nextRequest.exchange,
        ),
      ]);
      setAnalysis(analysisResult);
      setQuote(quoteResult);
    } catch (runError) {
      setError(runError instanceof Error ? runError.message : "Unknown error");
    } finally {
      setLoading(false);
    }
  };

  const saveToWatchlist = () => {
    const current = request;
    const raw = window.localStorage.getItem(WATCHLIST_STORAGE_KEY);
    let watchlist: AnalysisRequest[] = [];

    if (raw) {
      try {
        watchlist = JSON.parse(raw) as AnalysisRequest[];
      } catch {
        watchlist = [];
      }
    }

    const deduped = [current, ...watchlist].filter(
      (item, index, all) =>
        all.findIndex(
          (candidate) =>
            candidate.symbol === item.symbol &&
            candidate.asset_class === item.asset_class &&
            candidate.exchange === item.exchange &&
            candidate.timeframe === item.timeframe,
        ) === index,
    );

    window.localStorage.setItem(
      WATCHLIST_STORAGE_KEY,
      JSON.stringify(deduped.slice(0, 6)),
    );
    window.dispatchEvent(new Event("aureon-watchlist-updated"));
    setSaved(true);
    window.setTimeout(() => setSaved(false), 1600);
  };

  useEffect(() => {
    void runPrediction(PRESETS[0]);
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
      <div style={{ fontSize: "0.9rem", color: "#94a3b8" }}>{labels.title}</div>

      <div
        style={{
          marginTop: "0.75rem",
          display: "flex",
          gap: "0.5rem",
          flexWrap: "wrap",
        }}
      >
        {PRESETS.map((preset) => (
          <button
            key={`${preset.symbol}-${preset.exchange ?? "none"}`}
            onClick={() => {
              setRequest(preset);
              void runPrediction(preset);
            }}
            style={{
              background: "#1e293b",
              color: "#cbd5e1",
              border: "1px solid #334155",
              borderRadius: "9999px",
              padding: "0.35rem 0.75rem",
              cursor: "pointer",
              fontSize: "0.8rem",
            }}
          >
            {preset.symbol}
          </button>
        ))}
      </div>

      <div style={{ marginTop: "1rem", display: "grid", gap: "0.75rem" }}>
        <Field
          label={labels.symbol}
          value={request.symbol}
          onChange={(value) =>
            setRequest((prev) => ({ ...prev, symbol: value.toUpperCase() }))
          }
        />
        <div
          style={{
            display: "grid",
            gridTemplateColumns: "1fr 1fr",
            gap: "0.75rem",
          }}
        >
          <SelectField
            label={labels.assetClass}
            value={request.asset_class}
            onChange={(value) =>
              setRequest((prev) => ({ ...prev, asset_class: value }))
            }
            options={[
              ["stock", "stock"],
              ["crypto", "crypto"],
              ["etf", "etf"],
              ["forex", "forex"],
            ]}
          />
          <Field
            label={labels.exchange}
            value={request.exchange ?? ""}
            onChange={(value) =>
              setRequest((prev) => ({
                ...prev,
                exchange: value.trim() ? value.toUpperCase() : undefined,
              }))
            }
          />
        </div>
        <div
          style={{
            display: "grid",
            gridTemplateColumns: "1fr 1fr",
            gap: "0.75rem",
          }}
        >
          <SelectField
            label={labels.timeframe}
            value={request.timeframe}
            onChange={(value) =>
              setRequest((prev) => ({ ...prev, timeframe: value }))
            }
            options={[
              ["m5", "m5"],
              ["m15", "m15"],
              ["h1", "h1"],
              ["d1", "d1"],
            ]}
          />
          <Field
            label={labels.horizon}
            value={String(request.horizon_minutes)}
            onChange={(value) => {
              const parsed = Number(value);
              setRequest((prev) => ({
                ...prev,
                horizon_minutes:
                  Number.isFinite(parsed) && parsed > 0
                    ? parsed
                    : prev.horizon_minutes,
              }));
            }}
          />
        </div>
        <div
          style={{
            display: "grid",
            gridTemplateColumns: "1fr 1fr",
            gap: "0.75rem",
          }}
        >
          <button
            onClick={() => void runPrediction()}
            disabled={loading}
            style={{
              background: "#2563eb",
              color: "white",
              border: "none",
              borderRadius: "10px",
              padding: "0.8rem 1rem",
              fontWeight: 700,
              cursor: loading ? "wait" : "pointer",
            }}
          >
            {loading ? labels.running : labels.run}
          </button>
          <button
            onClick={saveToWatchlist}
            style={{
              background: saved ? "#16a34a" : "#1e293b",
              color: "#f8fafc",
              border: "1px solid #334155",
              borderRadius: "10px",
              padding: "0.8rem 1rem",
              fontWeight: 700,
              cursor: "pointer",
            }}
          >
            {saved ? labels.saved : labels.save}
          </button>
        </div>
      </div>

      <div
        style={{
          marginTop: "1rem",
          display: "grid",
          gridTemplateColumns: "1fr 1fr",
          gap: "0.75rem",
        }}
      >
        <Metric
          label={labels.source}
          value={analysis?.source ?? quote?.source ?? "—"}
        />
        <Metric label={labels.price} value={quote?.quote.last_price ?? "—"} />
        <Metric
          label={labels.signal}
          value={analysis?.decision.prediction.signal ?? "—"}
        />
        <Metric
          label={labels.confidence}
          value={
            analysis
              ? `${(analysis.decision.prediction.confidence_score * 100).toFixed(1)}%`
              : "—"
          }
        />
        <Metric
          label={labels.action}
          value={analysis?.decision.allocation.suggested_action ?? "—"}
        />
        <Metric
          label={labels.risk}
          value={analysis ? analysis.decision.risk.risk_score.toFixed(2) : "—"}
        />
      </div>

      {error && (
        <div
          style={{ marginTop: "1rem", color: "#f87171", fontSize: "0.8rem" }}
        >
          Error: {error}
        </div>
      )}
    </div>
  );
};

const Field = ({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
}) => (
  <label style={{ display: "grid", gap: "0.35rem" }}>
    <span style={{ fontSize: "0.75rem", color: "#64748b" }}>{label}</span>
    <input
      value={value}
      onChange={(event) => onChange(event.target.value)}
      style={{
        background: "#0f172a",
        color: "#f8fafc",
        border: "1px solid #334155",
        borderRadius: "8px",
        padding: "0.7rem 0.8rem",
      }}
    />
  </label>
);

const SelectField = ({
  label,
  value,
  onChange,
  options,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  options: Array<[string, string]>;
}) => (
  <label style={{ display: "grid", gap: "0.35rem" }}>
    <span style={{ fontSize: "0.75rem", color: "#64748b" }}>{label}</span>
    <select
      value={value}
      onChange={(event) => onChange(event.target.value)}
      style={{
        background: "#0f172a",
        color: "#f8fafc",
        border: "1px solid #334155",
        borderRadius: "8px",
        padding: "0.7rem 0.8rem",
      }}
    >
      {options.map(([optionValue, optionLabel]) => (
        <option key={optionValue} value={optionValue}>
          {optionLabel}
        </option>
      ))}
    </select>
  </label>
);

const Metric = ({ label, value }: { label: string; value: string }) => (
  <div
    style={{
      background: "#1a2234",
      padding: "0.75rem",
      borderRadius: "8px",
    }}
  >
    <div style={{ fontSize: "0.75rem", color: "#64748b" }}>{label}</div>
    <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
      {value}
    </div>
  </div>
);
