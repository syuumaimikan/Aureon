import React from "react";
import { BacktestRunResponse } from "../services/api";

interface BacktestSummaryCardProps {
  summary: BacktestRunResponse | null;
  error: string | null;
  labels: {
    title: string;
    source: string;
    model: string;
    decisions: string;
    trades: string;
    totalReturn: string;
    winRate: string;
    maxDrawdown: string;
    directionalAccuracy: string;
    signalCoverage: string;
    averageTradeReturn: string;
    profitFactor: string;
  };
}

export const BacktestSummaryCard: React.FC<BacktestSummaryCardProps> = ({
  summary,
  error,
  labels,
}) => {
  const result = summary?.result;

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
        <Metric label={labels.model} value={summary?.model ?? "—"} />
        <Metric
          label={labels.decisions}
          value={result ? String(result.decisions) : "—"}
        />
        <Metric
          label={labels.trades}
          value={result ? String(result.trades.length) : "—"}
        />
        <Metric
          label={labels.totalReturn}
          value={formatPercent(result?.total_return)}
        />
        <Metric
          label={labels.winRate}
          value={formatPercent(result?.win_rate)}
        />
        <Metric
          label={labels.maxDrawdown}
          value={formatPercent(result?.max_drawdown)}
        />
        <Metric
          label={labels.directionalAccuracy}
          value={formatPercent(result?.directional_accuracy)}
        />
        <Metric
          label={labels.signalCoverage}
          value={formatPercent(result?.signal_coverage)}
        />
        <Metric
          label={labels.averageTradeReturn}
          value={formatPercent(result?.average_trade_return)}
        />
        <Metric
          label={labels.profitFactor}
          value={formatRatio(result?.profit_factor)}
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

const Metric: React.FC<{ label: string; value: string }> = ({
  label,
  value,
}) => (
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

function formatPercent(value: number | undefined): string {
  if (value === undefined || Number.isNaN(value)) {
    return "—";
  }

  const normalized = Math.abs(value) <= 1 ? value * 100 : value;
  return `${normalized.toFixed(1)}%`;
}

function formatRatio(value: number | undefined): string {
  if (value === undefined || Number.isNaN(value)) {
    return "—";
  }

  return value.toFixed(2);
}
