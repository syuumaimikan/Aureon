import React from "react";
import { AnalysisSignalResponse } from "../services/api";

interface AnalysisSummaryCardProps {
  summary: AnalysisSignalResponse | null;
  error: string | null;
  labels: {
    title: string;
    source: string;
    regime: string;
    signal: string;
    confidence: string;
    risk: string;
    action: string;
    tradeable: string;
    yes: string;
    no: string;
  };
}

export const AnalysisSummaryCard: React.FC<AnalysisSummaryCardProps> = ({
  summary,
  error,
  labels,
}) => {
  const decision = summary?.decision;
  const isTradeable =
    decision?.prediction.is_tradeable && decision?.risk.allow_trade;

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
        <Metric label={labels.source} value={summary?.source ?? "—"} />
        <Metric label={labels.regime} value={decision?.regime.label ?? "—"} />
        <Metric label={labels.signal} value={decision?.prediction.signal ?? "—"} />
        <Metric
          label={labels.confidence}
          value={formatPercent(decision?.prediction.confidence_score)}
        />
        <Metric label={labels.risk} value={formatScore(decision?.risk.risk_score)} />
        <Metric
          label={labels.action}
          value={decision?.allocation.suggested_action ?? "—"}
        />
        <Metric
          label={labels.tradeable}
          value={summary ? (isTradeable ? labels.yes : labels.no) : "—"}
          fullWidth
        />
      </div>

      {error && (
        <div style={{ marginTop: "1rem", color: "#f87171", fontSize: "0.8rem" }}>
          Error: {error}
        </div>
      )}
    </div>
  );
};

const Metric: React.FC<{ label: string; value: string; fullWidth?: boolean }> = ({
  label,
  value,
  fullWidth = false,
}) => (
  <div
    style={{
      background: "#1a2234",
      padding: "0.75rem",
      borderRadius: "8px",
      gridColumn: fullWidth ? "1 / -1" : undefined,
    }}
  >
    <div style={{ fontSize: "0.75rem", color: "#64748b" }}>{label}</div>
    <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>{value}</div>
  </div>
);

function formatPercent(value: number | undefined): string {
  if (value === undefined || Number.isNaN(value)) {
    return "—";
  }

  const normalized = Math.abs(value) <= 1 ? value * 100 : value;
  return `${normalized.toFixed(1)}%`;
}

function formatScore(value: number | undefined): string {
  if (value === undefined || Number.isNaN(value)) {
    return "—";
  }

  return value.toFixed(2);
}
