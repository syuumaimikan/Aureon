import React from "react";
import { InstrumentCatalog } from "../services/api";

interface InstrumentCatalogCardProps {
  catalog: InstrumentCatalog | null;
  error: string | null;
  labels: {
    title: string;
    total: string;
    empty: string;
  };
}

export const InstrumentCatalogCard: React.FC<InstrumentCatalogCardProps> = ({
  catalog,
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

      <div
        style={{
          marginTop: "1rem",
          background: "#1a2234",
          padding: "0.75rem",
          borderRadius: "8px",
        }}
      >
        <div style={{ fontSize: "0.75rem", color: "#64748b" }}>{labels.total}</div>
        <div style={{ fontSize: "1rem", fontWeight: 600, marginTop: "4px" }}>
          {catalog ? String(catalog.count) : "—"}
        </div>
      </div>

      <div style={{ marginTop: "1rem", display: "grid", gap: "0.5rem" }}>
        {catalog && catalog.instruments.length > 0 ? (
          catalog.instruments.slice(0, 5).map((instrument) => (
            <div
              key={`${instrument.id.asset_class}-${instrument.id.symbol}`}
              style={{
                display: "flex",
                justifyContent: "space-between",
                gap: "1rem",
                background: "#1a2234",
                padding: "0.75rem",
                borderRadius: "8px",
              }}
            >
              <div>
                <div style={{ fontWeight: 600 }}>{instrument.id.symbol}</div>
                <div style={{ color: "#94a3b8", fontSize: "0.8rem" }}>
                  {instrument.display_name}
                </div>
              </div>
              <div style={{ color: "#60a5fa", fontSize: "0.8rem", textTransform: "uppercase" }}>
                {instrument.id.asset_class}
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
