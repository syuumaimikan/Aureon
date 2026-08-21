import React from "react";
import { AnalysisComparison } from "../services/api";

interface ModelComparisonCardProps {
  comparison: AnalysisComparison | null;
  error: string | null;
  labels: {
    title: string;
    primary: string;
    consensus: string;
    agreement: string;
    disagreement: string;
    expectedReturn: string;
    signal: string;
    confidence: string;
    models: string;
  };
}

export const ModelComparisonCard: React.FC<ModelComparisonCardProps> = ({
  comparison,
  error,
  labels,
}) => {
  const models = comparison?.candidates ?? [];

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
        <Metric
          label={labels.primary}
          value={comparison?.primary_model ?? "—"}
        />
        <Metric
          label={labels.consensus}
          value={comparison?.consensus.dominant_signal ?? "—"}
        />
        <Metric
          label={labels.agreement}
          value={formatPercent(comparison?.consensus.agreement_score)}
        />
        <Metric
          label={labels.disagreement}
          value={formatPercent(comparison?.consensus.disagreement_score)}
        />
        <Metric
          label={labels.expectedReturn}
          value={formatPercent(comparison?.ensemble_prediction.expected_return)}
        />
        <Metric
          label={labels.confidence}
          value={formatPercent(
            comparison?.ensemble_prediction.confidence_score,
          )}
        />
      </div>

      <div style={{ marginTop: "1rem", fontSize: "0.8rem", color: "#94a3b8" }}>
        {labels.models}
      </div>
      <div style={{ marginTop: "0.6rem", display: "grid", gap: "0.65rem" }}>
        {models.map((model) => (
          <div
            key={model.model_key}
            style={{
              background: "#1a2234",
              borderRadius: "8px",
              padding: "0.75rem",
              border: "1px solid #243041",
            }}
          >
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                gap: "0.5rem",
              }}
            >
              <div>
                <div style={{ fontWeight: 700 }}>{model.display_name}</div>
                <div
                  style={{
                    fontSize: "0.75rem",
                    color: "#64748b",
                    marginTop: "0.15rem",
                  }}
                >
                  {model.model_key}
                </div>
              </div>
              <div style={{ fontSize: "0.8rem", color: "#93c5fd" }}>
                w {model.weight.toFixed(2)}
              </div>
            </div>
            <div
              style={{
                marginTop: "0.6rem",
                display: "grid",
                gridTemplateColumns: "1fr 1fr 1fr",
                gap: "0.45rem",
              }}
            >
              <MiniMetric
                label={labels.signal}
                value={model.prediction.signal}
              />
              <MiniMetric
                label={labels.confidence}
                value={formatPercent(model.prediction.confidence_score)}
              />
              <MiniMetric
                label={labels.expectedReturn}
                value={formatPercent(model.prediction.expected_return)}
              />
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

const Metric = ({ label, value }: { label: string; value: string }) => (
  <div
    style={{ background: "#1a2234", padding: "0.75rem", borderRadius: "8px" }}
  >
    <div style={{ fontSize: "0.75rem", color: "#64748b" }}>{label}</div>
    <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
      {value}
    </div>
  </div>
);

const MiniMetric = ({ label, value }: { label: string; value: string }) => (
  <div
    style={{ background: "#0f172a", padding: "0.5rem", borderRadius: "8px" }}
  >
    <div style={{ fontSize: "0.68rem", color: "#64748b" }}>{label}</div>
    <div style={{ fontSize: "0.82rem", fontWeight: 600, marginTop: "3px" }}>
      {value}
    </div>
  </div>
);

function formatPercent(value: number | string | undefined): string {
  if (value === undefined) {
    return "—";
  }

  const numeric = typeof value === "string" ? Number(value) : value;
  if (Number.isNaN(numeric)) {
    return "—";
  }

  const normalized = Math.abs(numeric) <= 1 ? numeric * 100 : numeric;
  return `${normalized.toFixed(1)}%`;
}
