import React from "react";
import { BacktestModelComparisonResponse } from "../services/api";

interface BacktestModelComparisonCardProps {
  comparison: BacktestModelComparisonResponse | null;
  error: string | null;
  labels: {
    title: string;
    winner: string;
    score: string;
    totalReturn: string;
    directionalAccuracy: string;
    profitFactor: string;
    excessReturn: string;
  };
}

export const BacktestModelComparisonCard: React.FC<BacktestModelComparisonCardProps> = ({
  comparison,
  error,
  labels,
}) => {
  const models = comparison?.comparison.models ?? [];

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
      <div style={{ marginTop: "0.75rem", color: "#e2e8f0", fontWeight: 700 }}>
        {labels.winner}: {comparison?.comparison.winner_model_key ?? "—"}
      </div>

      <div style={{ marginTop: "1rem", display: "grid", gap: "0.75rem" }}>
        {models.map((model) => (
          <div
            key={model.model_key}
            style={{
              background: "#1a2234",
              borderRadius: "10px",
              padding: "0.9rem",
              border: "1px solid #243041",
            }}
          >
            <div style={{ display: "flex", justifyContent: "space-between", gap: "0.75rem" }}>
              <div>
                <div style={{ fontWeight: 700 }}>{model.display_name}</div>
                <div style={{ fontSize: "0.78rem", color: "#94a3b8", marginTop: "0.15rem" }}>
                  {model.model_key}
                </div>
              </div>
              <div style={{ color: model.score >= 0 ? "#86efac" : "#fca5a5", fontWeight: 700 }}>
                {labels.score}: {model.score.toFixed(3)}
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
              <MiniMetric label={labels.totalReturn} value={formatPercent(model.result.total_return)} />
              <MiniMetric
                label={labels.directionalAccuracy}
                value={formatPercent(model.result.directional_accuracy)}
              />
              <MiniMetric label={labels.profitFactor} value={model.result.profit_factor.toFixed(2)} />
              <MiniMetric label={labels.excessReturn} value={formatPercent(model.excess_return)} />
            </div>
          </div>
        ))}
      </div>

      {error && (
        <div style={{ marginTop: "1rem", color: "#f87171", fontSize: "0.8rem" }}>
          Error: {error}
        </div>
      )}
    </div>
  );
};

const MiniMetric = ({ label, value }: { label: string; value: string }) => (
  <div style={{ background: "#0f172a", borderRadius: "8px", padding: "0.55rem 0.65rem" }}>
    <div style={{ fontSize: "0.7rem", color: "#64748b" }}>{label}</div>
    <div style={{ marginTop: "0.2rem", fontSize: "0.9rem", fontWeight: 600 }}>{value}</div>
  </div>
);

function formatPercent(value: number): string {
  if (Number.isNaN(value)) {
    return "—";
  }
  const normalized = Math.abs(value) <= 1 ? value * 100 : value;
  return `${normalized.toFixed(1)}%`;
}
