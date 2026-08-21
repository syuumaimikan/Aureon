import React from "react";
import { BacktestLeaderboardResponse } from "../services/api";

interface BacktestLeaderboardCardProps {
  leaderboard: BacktestLeaderboardResponse | null;
  error: string | null;
  labels: {
    title: string;
    empty: string;
    symbol: string;
    model: string;
    score: string;
    totalReturn: string;
    directionalAccuracy: string;
    maxDrawdown: string;
    benchmarkReturn: string;
    excessReturn: string;
  };
}

export const BacktestLeaderboardCard: React.FC<
  BacktestLeaderboardCardProps
> = ({ leaderboard, error, labels }) => {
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
          <div style={{ color: "#64748b", fontSize: "0.9rem" }}>
            {labels.empty}
          </div>
        )}

        {items.map((item) => (
          <div
            key={`${item.instrument.symbol}-${item.instrument.exchange ?? "none"}`}
            style={{
              background: "#1a2234",
              borderRadius: "10px",
              padding: "0.9rem",
              border: "1px solid #243041",
            }}
          >
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: "0.75rem",
              }}
            >
              <div>
                <div style={{ fontWeight: 700, color: "#f8fafc" }}>
                  #{item.rank} {item.instrument.symbol}
                </div>
                <div
                  style={{
                    fontSize: "0.8rem",
                    color: "#94a3b8",
                    marginTop: "0.2rem",
                  }}
                >
                  {item.display_name}
                  {item.instrument.exchange
                    ? ` · ${item.instrument.exchange}`
                    : ""}
                </div>
              </div>
              <div
                style={{
                  background:
                    item.score >= 0
                      ? "rgba(34,197,94,0.15)"
                      : "rgba(248,113,113,0.15)",
                  color: item.score >= 0 ? "#86efac" : "#fca5a5",
                  borderRadius: "9999px",
                  padding: "0.3rem 0.65rem",
                  fontSize: "0.8rem",
                  fontWeight: 700,
                }}
              >
                {labels.score}: {item.score.toFixed(3)}
              </div>
            </div>

            <div
              style={{
                marginTop: "0.75rem",
                display: "grid",
                gridTemplateColumns: "1fr 1fr",
                gap: "0.55rem",
              }}
            >
              <MiniMetric
                label={labels.totalReturn}
                value={formatPercent(item.result.total_return)}
              />
              <MiniMetric
                label={labels.directionalAccuracy}
                value={formatPercent(item.result.directional_accuracy)}
              />
              <MiniMetric
                label={labels.maxDrawdown}
                value={formatPercent(item.result.max_drawdown)}
              />
              <MiniMetric
                label={labels.benchmarkReturn}
                value={formatPercent(item.benchmark_return)}
              />
              <MiniMetric
                label={labels.excessReturn}
                value={formatPercent(item.excess_return)}
              />
              <MiniMetric label={labels.symbol} value={item.source} />
              <MiniMetric label={labels.model} value={item.model} />
            </div>
          </div>
        ))}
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

const MiniMetric = ({ label, value }: { label: string; value: string }) => (
  <div
    style={{
      background: "#0f172a",
      borderRadius: "8px",
      padding: "0.55rem 0.65rem",
    }}
  >
    <div style={{ fontSize: "0.7rem", color: "#64748b" }}>{label}</div>
    <div style={{ marginTop: "0.2rem", fontSize: "0.9rem", fontWeight: 600 }}>
      {value}
    </div>
  </div>
);

function formatPercent(value: number): string {
  if (Number.isNaN(value)) {
    return "—";
  }

  const normalized = Math.abs(value) <= 1 ? value * 100 : value;
  return `${normalized.toFixed(1)}%`;
}
