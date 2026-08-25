import React from "react";

import type { PaperAccount, PaperPosition } from "../../services/trading";

export interface HoldingsBreakdownLabels {
  title: string;
  empty: string;
  symbol: string;
  quantity: string;
  averagePrice: string;
  markPrice: string;
  marketValue: string;
  pnl: string;
  openedAt: string;
  totals: string;
  cash: string;
  invested: string;
  equity: string;
  realized: string;
  unrealized: string;
  totalReturn: string;
  dividends: string;
  dividendsUnavailable: string;
}

interface Props {
  account: PaperAccount | null;
  locale: string;
  labels: HoldingsBreakdownLabels;
  onSelect?: (position: PaperPosition) => void;
}

function money(value: number, locale: string, currency: string): string {
  // `currency` comes from the account rather than being assumed, so a JPY
  // account is not rendered with cents it does not have.
  try {
    return value.toLocaleString(locale, { style: "currency", currency });
  } catch {
    // An unrecognised currency code must not blank the whole table.
    return `${value.toLocaleString(locale)} ${currency}`;
  }
}

export const HoldingsBreakdown: React.FC<Props> = ({
  account,
  locale,
  labels,
  onSelect,
}) => {
  if (!account) {
    return (
      <section className="panel">
        <h2 className="panel__title">{labels.title}</h2>
        <p className="muted">{labels.empty}</p>
      </section>
    );
  }

  const currency = account.base_currency;
  const invested = account.positions.reduce(
    (total, position) => total + position.market_value,
    0,
  );

  return (
    <section className="panel">
      <h2 className="panel__title">{labels.title}</h2>

      <dl className="stat-grid">
        <div className="stat">
          <dt>{labels.equity}</dt>
          <dd className="mono">{money(account.total_equity, locale, currency)}</dd>
        </div>
        <div className="stat">
          <dt>{labels.cash}</dt>
          <dd className="mono">{money(account.cash, locale, currency)}</dd>
        </div>
        <div className="stat">
          <dt>{labels.invested}</dt>
          <dd className="mono">{money(invested, locale, currency)}</dd>
        </div>
        <div className="stat">
          <dt>{labels.realized}</dt>
          <dd className={`mono ${account.realized_pnl >= 0 ? "up" : "down"}`}>
            {money(account.realized_pnl, locale, currency)}
          </dd>
        </div>
        <div className="stat">
          <dt>{labels.unrealized}</dt>
          <dd className={`mono ${account.unrealized_pnl >= 0 ? "up" : "down"}`}>
            {money(account.unrealized_pnl, locale, currency)}
          </dd>
        </div>
        <div className="stat">
          <dt>{labels.totalReturn}</dt>
          <dd className={`mono ${account.total_return >= 0 ? "up" : "down"}`}>
            {(account.total_return * 100).toFixed(2)}%
          </dd>
        </div>
      </dl>

      {account.positions.length === 0 ? (
        <p className="muted">{labels.empty}</p>
      ) : (
        <div className="table-scroll">
          <table className="data-table">
            <thead>
              <tr>
                <th>{labels.symbol}</th>
                <th className="numeric">{labels.quantity}</th>
                <th className="numeric">{labels.averagePrice}</th>
                <th className="numeric">{labels.markPrice}</th>
                <th className="numeric">{labels.marketValue}</th>
                <th className="numeric">{labels.pnl}</th>
                <th>{labels.openedAt}</th>
              </tr>
            </thead>
            <tbody>
              {account.positions.map((position) => (
                <tr
                  key={`${position.instrument.symbol}-${position.opened_at}`}
                  onClick={() => onSelect?.(position)}
                  className={onSelect ? "is-clickable" : undefined}
                >
                  <td>
                    <strong>{position.instrument.symbol}</strong>
                  </td>
                  <td className="numeric mono">
                    {position.quantity.toLocaleString(locale)}
                  </td>
                  <td className="numeric mono">
                    {money(position.average_price, locale, currency)}
                  </td>
                  <td className="numeric mono">
                    {money(position.mark_price, locale, currency)}
                  </td>
                  <td className="numeric mono">
                    {money(position.market_value, locale, currency)}
                  </td>
                  <td
                    className={`numeric mono ${
                      position.unrealized_pnl >= 0 ? "up" : "down"
                    }`}
                  >
                    {money(position.unrealized_pnl, locale, currency)}
                    <span className="small">
                      {" "}
                      ({position.unrealized_pnl_pct >= 0 ? "+" : ""}
                      {position.unrealized_pnl_pct.toFixed(2)}%)
                    </span>
                  </td>
                  <td className="small muted">
                    {new Date(position.opened_at).toLocaleDateString(locale)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <h3 className="panel__subtitle">{labels.dividends}</h3>
      {/* Stated plainly rather than shown as an empty table. A dividend
          section that looks populated-but-zero would read as "this holding
          paid nothing", which is a different claim from "not tracked yet". */}
      <p className="muted small">{labels.dividendsUnavailable}</p>
    </section>
  );
};
