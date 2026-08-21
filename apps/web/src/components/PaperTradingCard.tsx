import React from "react";
import { PaperTradingState } from "../services/api";

interface PaperTradingCardProps {
  state: PaperTradingState | null;
  error: string | null;
  labels: {
    title: string;
    cash: string;
    equity: string;
    realizedPnl: string;
    unrealizedPnl: string;
    markPrice: string;
    positions: string;
    orders: string;
  };
}

export const PaperTradingCard: React.FC<PaperTradingCardProps> = ({
  state,
  error,
  labels,
}) => {
  const latestEquity = state?.equity_history[state.equity_history.length - 1];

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
        <Metric label={labels.cash} value={formatCurrency(state?.cash)} />
        <Metric
          label={labels.equity}
          value={formatCurrency(state?.total_equity ?? latestEquity?.equity)}
        />
        <Metric
          label={labels.realizedPnl}
          value={formatSignedCurrency(state?.realized_pnl)}
        />
        <Metric
          label={labels.unrealizedPnl}
          value={formatSignedCurrency(state?.unrealized_pnl)}
        />
        <Metric
          label={labels.markPrice}
          value={formatCurrency(state?.last_mark_price ?? undefined)}
        />
        <Metric
          label={labels.positions}
          value={state ? String(state.positions.length) : "—"}
        />
        <Metric
          label={labels.orders}
          value={state ? String(state.orders.length) : "—"}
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

function formatCurrency(value: number | undefined): string {
  if (value === undefined || Number.isNaN(value)) {
    return "—";
  }

  return `$${value.toFixed(2)}`;
}

function formatSignedCurrency(value: number | undefined): string {
  if (value === undefined || Number.isNaN(value)) {
    return "—";
  }

  const sign = value > 0 ? "+" : "";
  return `${sign}$${value.toFixed(2)}`;
}
