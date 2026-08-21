import React from "react";
import { SyncHistoryResponse } from "../services/api";

interface SyncHistoryCardProps {
  history: SyncHistoryResponse | null;
  error: string | null;
  labels: {
    title: string;
    empty: string;
  };
}

export const SyncHistoryCard: React.FC<SyncHistoryCardProps> = ({
  history,
  error,
  labels,
}) => {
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

      <div style={{ marginTop: "1rem", display: "grid", gap: "0.5rem" }}>
        {history && history.jobs.length > 0 ? (
          history.jobs.map((job) => (
            <div
              key={job.id}
              style={{
                background: "#1a2234",
                padding: "0.75rem",
                borderRadius: "8px",
              }}
            >
              <div style={{ display: "flex", justifyContent: "space-between", gap: "1rem" }}>
                <div style={{ fontWeight: 600 }}>{job.job_type}</div>
                <div style={{ color: "#60a5fa", textTransform: "uppercase", fontSize: "0.8rem" }}>
                  {job.status}
                </div>
              </div>
              <div style={{ color: "#94a3b8", fontSize: "0.8rem", marginTop: "4px" }}>
                {job.timeframe} · {job.synced_instruments}/{job.requested_instruments} instruments
              </div>
            </div>
          ))
        ) : (
          <div style={{ color: "#94a3b8", fontSize: "0.85rem" }}>{labels.empty}</div>
        )}
      </div>

      {error && (
        <div style={{ marginTop: "1rem", color: "#f87171", fontSize: "0.8rem" }}>
          Error: {error}
        </div>
      )}
    </div>
  );
};
