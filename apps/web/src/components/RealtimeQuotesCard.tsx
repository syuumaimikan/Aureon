interface LiveQuote {
  timestamp: string;
  bid: string;
  ask: string;
  last_price: string;
  volume_24h: string | null;
}

interface RealtimeQuoteItem {
  symbol: string;
  asset_class: string;
  exchange: string | null;
  display_name: string;
  source: string;
  quote: LiveQuote;
}

interface RealtimeQuotesCardProps {
  quotes: RealtimeQuoteItem[];
  error: string | null;
  labels: {
    title: string;
    empty: string;
    price: string;
    bid: string;
    ask: string;
    time: string;
  };
}

export const RealtimeQuotesCard = ({
  quotes,
  error,
  labels,
}: RealtimeQuotesCardProps) => {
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
        {quotes.length > 0 ? (
          quotes.map((item) => (
            <div
              key={`${item.symbol}-${item.exchange ?? "none"}`}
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
                }}
              >
                <div>
                  <div style={{ fontWeight: 600 }}>{item.symbol}</div>
                  <div style={{ color: "#94a3b8", fontSize: "0.8rem", marginTop: "4px" }}>
                    {item.display_name}
                    {item.exchange ? ` · ${item.exchange}` : ""}
                  </div>
                </div>
                <div style={{ textAlign: "right" }}>
                  <div style={{ fontWeight: 700, color: "#f8fafc" }}>
                    {item.quote.last_price}
                  </div>
                  <div style={{ color: "#64748b", fontSize: "0.75rem", marginTop: "4px" }}>
                    {item.source}
                  </div>
                </div>
              </div>

              <div
                style={{
                  marginTop: "0.75rem",
                  display: "grid",
                  gridTemplateColumns: "repeat(3, 1fr)",
                  gap: "0.5rem",
                }}
              >
                <Metric label={labels.price} value={item.quote.last_price} />
                <Metric label={labels.bid} value={item.quote.bid} />
                <Metric label={labels.ask} value={item.quote.ask} />
              </div>

              <div style={{ color: "#64748b", fontSize: "0.75rem", marginTop: "0.5rem" }}>
                {labels.time}: {new Date(item.quote.timestamp).toLocaleString()}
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

const Metric = ({ label, value }: { label: string; value: string }) => (
  <div
    style={{
      background: "#0f172a",
      padding: "0.5rem",
      borderRadius: "8px",
    }}
  >
    <div style={{ fontSize: "0.7rem", color: "#64748b" }}>{label}</div>
    <div style={{ fontSize: "0.9rem", fontWeight: 600, marginTop: "4px" }}>{value}</div>
  </div>
);
