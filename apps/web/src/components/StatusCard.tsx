import React from "react";
import { ApiMeta, HealthStatus } from "../services/api";

interface StatusCardProps {
  status: HealthStatus | null;
  meta: ApiMeta | null;
  error: string | null;
  labels: {
    backend: string;
    connected: string;
    disconnected: string;
    enabled: string;
    disabled: string;
    uptime: string;
    version: string;
    environment: string;
    languages: string;
    assetClasses: string;
    database: string;
    marketData: string;
    auth: string;
    paper: string;
    autoSync: string;
  };
}

export const StatusCard: React.FC<StatusCardProps> = ({
  status,
  meta,
  error,
  labels,
}) => {
  const isHealthy = status?.status === "healthy";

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
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
        }}
      >
        <span style={{ fontSize: "0.9rem", color: "#94a3b8" }}>
          {labels.backend}
        </span>
        <span
          style={{
            fontSize: "0.75rem",
            fontWeight: 600,
            padding: "0.2rem 0.6rem",
            borderRadius: "9999px",
            backgroundColor: isHealthy
              ? "rgba(16, 185, 129, 0.15)"
              : "rgba(239, 68, 68, 0.15)",
            color: isHealthy ? "#34d399" : "#f87171",
          }}
        >
          {isHealthy ? labels.connected : labels.disconnected}
        </span>
      </div>

      <div
        style={{
          marginTop: "1rem",
          display: "grid",
          gridTemplateColumns: "1fr 1fr",
          gap: "0.75rem",
        }}
      >
        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.version}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {(status?.version ?? meta?.version)
              ? `v${status?.version ?? meta?.version}`
              : "—"}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.uptime}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {status ? `${status.uptime_seconds}s` : "—"}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.environment}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {status?.environment ?? meta?.environment ?? "—"}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.languages}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {meta ? meta.supported_languages.join(" / ") : "—"}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.assetClasses}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {meta ? meta.supported_asset_classes.length : "—"}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.database}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {formatFlag(
              status?.database_connected ?? meta?.database_connected,
              labels,
            )}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.marketData}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {status?.market_data_provider ?? meta?.market_data_provider ?? "—"}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.auth}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {formatFlag(status?.auth_enabled ?? meta?.auth_enabled, labels)}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.paper}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {formatFlag(
              status?.paper_trading_enabled ?? meta?.paper_trading_enabled,
              labels,
            )}
          </div>
        </div>

        <div
          style={{
            background: "#1a2234",
            padding: "0.75rem",
            borderRadius: "8px",
          }}
        >
          <div style={{ fontSize: "0.75rem", color: "#64748b" }}>
            {labels.autoSync}
          </div>
          <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
            {formatFlag(
              status?.auto_sync_enabled ?? meta?.auto_sync_enabled,
              labels,
            )}
          </div>
        </div>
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

function formatFlag(
  value: boolean | undefined,
  labels: Pick<StatusCardProps["labels"], "enabled" | "disabled">,
): string {
  if (value === undefined) {
    return "—";
  }

  return value ? labels.enabled : labels.disabled;
}
