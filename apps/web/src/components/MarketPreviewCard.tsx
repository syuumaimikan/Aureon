import React from "react";
import { CandleSnapshot } from "../services/api";

interface MarketPreviewCardProps {
  snapshot: CandleSnapshot | null;
  error: string | null;
  labels: {
    title: string;
    source: string;
    symbol: string;
    timeframe: string;
    candles: string;
    latestClose: string;
  };
}

export const MarketPreviewCard: React.FC<MarketPreviewCardProps> = ({
  snapshot,
  error,
  labels,
}) => {
  const latestCandle = snapshot?.candles[snapshot.candles.length - 1];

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
          marginTop: "1rem",
          display: "grid",
          gridTemplateColumns: "1fr 1fr",
          gap: "0.75rem",
        }}
      >
        <Metric label={labels.source} value={snapshot?.source ?? "—"} />
        <Metric label={labels.symbol} value={snapshot?.symbol ?? "—"} />
        <Metric label={labels.timeframe} value={snapshot?.timeframe ?? "—"} />
        <Metric
          label={labels.candles}
          value={snapshot ? String(snapshot.candle_count) : "—"}
        />
        <Metric
          label={labels.latestClose}
          value={latestCandle?.close ?? "—"}
          fullWidth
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

const Metric: React.FC<{
  label: string;
  value: string;
  fullWidth?: boolean;
}> = ({ label, value, fullWidth = false }) => (
  <div
    style={{
      background: "#1a2234",
      padding: "0.75rem",
      borderRadius: "8px",
      gridColumn: fullWidth ? "1 / -1" : undefined,
    }}
  >
    <div style={{ fontSize: "0.75rem", color: "#64748b" }}>{label}</div>
    <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
      {value}
    </div>
  </div>
);
