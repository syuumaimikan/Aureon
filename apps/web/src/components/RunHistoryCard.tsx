interface RunHistoryItemBase {
  id: string;
  instrument: {
    symbol: string;
    asset_class: string;
    exchange: string | null;
  };
  timeframe: string;
  source: string;
  created_at: string;
  candle_count: number;
}

interface RunHistoryCardProps<T extends RunHistoryItemBase> {
  title: string;
  empty: string;
  error: string | null;
  runs: T[];
  metricLabel: string;
  metricFormatter: (item: T) => string;
}

export const RunHistoryCard = <T extends RunHistoryItemBase>({
  title,
  empty,
  error,
  runs,
  metricLabel,
  metricFormatter,
}: RunHistoryCardProps<T>) => {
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
      <div style={{ fontSize: "0.9rem", color: "#94a3b8" }}>{title}</div>

      <div style={{ marginTop: "1rem", display: "grid", gap: "0.5rem" }}>
        {runs.length > 0 ? (
          runs.map((run) => (
            <div
              key={run.id}
              style={{
                background: "#1a2234",
                padding: "0.75rem",
                borderRadius: "8px",
              }}
            >
              <div
                style={{
                  display: "flex",
                  justifyContent: "space-between",
                  gap: "1rem",
                  alignItems: "center",
                }}
              >
                <div style={{ fontWeight: 600 }}>
                  {run.instrument.symbol}
                  <span
                    style={{
                      color: "#94a3b8",
                      marginLeft: "0.5rem",
                      fontWeight: 400,
                    }}
                  >
                    {run.timeframe}
                  </span>
                </div>
                <div style={{ color: "#60a5fa", fontSize: "0.8rem" }}>
                  {run.source}
                </div>
              </div>
              <div
                style={{
                  color: "#94a3b8",
                  fontSize: "0.8rem",
                  marginTop: "4px",
                }}
              >
                {metricLabel}: {metricFormatter(run)}
              </div>
              <div
                style={{
                  color: "#64748b",
                  fontSize: "0.75rem",
                  marginTop: "4px",
                }}
              >
                {new Date(run.created_at).toLocaleString()} · {run.candle_count}{" "}
                candles
              </div>
            </div>
          ))
        ) : (
          <div style={{ color: "#94a3b8", fontSize: "0.85rem" }}>{empty}</div>
        )}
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
