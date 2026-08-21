import React from "react";
import { BacktestModelLeaderboardResponse } from "../services/api";

interface BacktestModelLeaderboardCardProps {
  leaderboard: BacktestModelLeaderboardResponse | null;
  error: string | null;
  labels: {
    title: string;
    empty: string;
    model: string;
    score: string;
    totalReturn: string;
    excessReturn: string;
  };
}

export const BacktestModelLeaderboardCard: React.FC<BacktestModelLeaderboardCardProps> = ({
  leaderboard,
  error,
  labels,
}) => {
  const items = leaderboard?.items ?? [];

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

      <div style={{ marginTop: "1rem", display: "grid", gap: "0.75rem" }}>
        {items.length === 0 && (
          <div style={{ color: "#64748b", fontSize: "0.9rem" }}>{labels.empty}</div>
        )}

        {items.slice(0, 8).map((item) => (
          <div
            key={`${item.instrument.symbol}-${item.model}-${item.rank}`}
            style={{
              background: "#1a2234",
              borderRadius: "10px",
              padding: "0.85rem",
              border: "1px solid #243041",
            }}
          >
            <div style={{ display: "flex", justifyContent: "space-between", gap: "0.75rem" }}>
              <div>
                <div style={{ fontWeight: 700 }}>
                  #{item.rank} {item.instrument.symbol}
                </div>
                <div style={{ fontSize: "0.78rem", color: "#94a3b8", marginTop: "0.15rem" }}>
                  {item.display_name}
                </div>
              </div>
              <div style={{ color: "#93c5fd", fontSize: "0.8rem" }}>
                {labels.model}: {item.model}
              </div>
            </div>

            <div
              style={{
                marginTop: "0.7rem",
                display: "grid",
                gridTemplateColumns: "1fr 1fr 1fr",
                gap: "0.45rem",
              }}
            >
              <MiniMetric label={labels.score} value={item.score.toFixed(3)} />
              <MiniMetric label={labels.totalReturn} value={formatPercent(item.result.total_return)} />
              <MiniMetric label={labels.excessReturn} value={formatPercent(item.excess_return)} />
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
  <div style={{ background: "#0f172a", borderRadius: "8px", padding: "0.5rem" }}>
    <div style={{ fontSize: "0.68rem", color: "#64748b" }}>{label}</div>
    <div style={{ fontSize: "0.82rem", fontWeight: 600, marginTop: "3px" }}>{value}</div>
  </div>
);

function formatPercent(value: number): string {
  if (Number.isNaN(value)) {
    return "—";
  }
  const normalized = Math.abs(value) <= 1 ? value * 100 : value;
  return `${normalized.toFixed(1)}%`;
}
