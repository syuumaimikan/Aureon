import React from "react";

import type { PaperAccount } from "../../services/trading";

interface PortfolioPanelProps {
  account: PaperAccount | null;
  labels: {
    title: string;
    equity: string;
    cash: string;
    unrealized: string;
    realized: string;
    totalReturn: string;
    positions: string;
    noPositions: string;
    recentOrders: string;
    noOrders: string;
    empty: string;
  };
  onSelectSymbol: (symbol: string, assetClass: string, exchange: string | null) => void;
}

function money(value: number): string {
  return value.toLocaleString(undefined, {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  });
}

function signed(value: number): string {
  return `${value >= 0 ? "+" : ""}${money(value)}`;
}

export const PortfolioPanel: React.FC<PortfolioPanelProps> = ({
  account,
  labels,
  onSelectSymbol,
}) => {
  if (!account) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted">{labels.empty}</p>
      </section>
    );
  }

  return (
    <section className="panel portfolio-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        <span className={account.total_return >= 0 ? "up" : "down"}>
          {account.total_return >= 0 ? "+" : ""}
          {(account.total_return * 100).toFixed(2)}%
        </span>
      </header>

      <dl className="stat-list stat-list--compact">
        <div>
          <dt>{labels.equity}</dt>
          <dd className="mono">{money(account.total_equity)}</dd>
        </div>
        <div>
          <dt>{labels.cash}</dt>
          <dd className="mono">{money(account.cash)}</dd>
        </div>
        <div>
          <dt>{labels.unrealized}</dt>
          <dd className={`mono ${account.unrealized_pnl >= 0 ? "up" : "down"}`}>
            {signed(account.unrealized_pnl)}
          </dd>
        </div>
        <div>
          <dt>{labels.realized}</dt>
          <dd className={`mono ${account.realized_pnl >= 0 ? "up" : "down"}`}>
            {signed(account.realized_pnl)}
          </dd>
        </div>
      </dl>

      <h4>{labels.positions}</h4>
      {account.positions.length === 0 ? (
        <p className="muted small">{labels.noPositions}</p>
      ) : (
        <table className="data-table">
          <tbody>
            {account.positions.map((position) => (
              <tr key={position.instrument.symbol}>
                <td>
                  <button
                    type="button"
                    className="link-button"
                    onClick={() =>
                      onSelectSymbol(
                        position.instrument.symbol,
                        position.instrument.asset_class,
                        position.instrument.exchange,
                      )
                    }
                  >
                    {position.instrument.symbol}
                  </button>
                </td>
                <td className="mono">{position.quantity.toFixed(4)}</td>
                <td className="mono">{money(position.mark_price)}</td>
                <td
                  className={`mono ${position.unrealized_pnl >= 0 ? "up" : "down"}`}
                >
                  {signed(position.unrealized_pnl)}
                  <span className="small">
                    {" "}
                    ({(position.unrealized_pnl_pct * 100).toFixed(2)}%)
                  </span>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      <h4>{labels.recentOrders}</h4>
      {account.orders.length === 0 ? (
        <p className="muted small">{labels.noOrders}</p>
      ) : (
        <table className="data-table">
          <tbody>
            {/* Newest first: the most recent fill is what the user just did. */}
            {[...account.orders]
              .reverse()
              .slice(0, 8)
              .map((order) => (
                <tr key={order.id}>
                  <td className={order.side === "buy" ? "up" : "down"}>
                    {order.side.toUpperCase()}
                  </td>
                  <td>{order.instrument.symbol}</td>
                  <td className="mono">{order.quantity.toFixed(4)}</td>
                  <td className="mono">{money(order.price)}</td>
                  <td className="small muted">{order.source}</td>
                </tr>
              ))}
          </tbody>
        </table>
      )}
    </section>
  );
};
