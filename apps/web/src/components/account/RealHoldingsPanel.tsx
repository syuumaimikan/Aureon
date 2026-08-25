import React, { useCallback, useEffect, useState } from "react";

import {
  deleteDividend,
  deleteHolding,
  fetchRealPortfolio,
  saveDividend,
  saveHolding,
  type Dividend,
  type Holding,
  type RealPortfolio,
} from "../../services/holdings";

export interface RealHoldingsLabels {
  title: string;
  intro: string;
  signInRequired: string;
  empty: string;
  add: string;
  addDividend: string;
  edit: string;
  remove: string;
  confirmRemove: string;
  save: string;
  saving: string;
  cancel: string;
  symbol: string;
  exchange: string;
  exchangeHint: string;
  assetClass: string;
  quantity: string;
  averagePrice: string;
  currency: string;
  currencyHint: string;
  acquiredAt: string;
  note: string;
  cost: string;
  value: string;
  pnl: string;
  dividends: string;
  totals: string;
  unpricedTitle: string;
  source: string;
  sourceManual: string;
  sourceExchange: string;
  sourceBroker: string;
  gross: string;
  taxWithheld: string;
  net: string;
  paidAt: string;
  noDividends: string;
}

interface Props {
  signedIn: boolean;
  locale: string;
  labels: RealHoldingsLabels;
  onSelectSymbol?: (
    symbol: string,
    assetClass: string,
    exchange: string | null,
  ) => void;
}

const ASSET_CLASSES = ["stock", "etf", "crypto", "forex", "commodity", "index"];

const CURRENCIES = ["JPY", "USD", "EUR", "GBP", "AUD", "CAD", "KRW", "HKD", "CHF"];

function today(): string {
  return new Date().toISOString().slice(0, 10);
}

/** Blank form state, so "add" always starts clean. */
function emptyHolding() {
  return {
    id: "",
    symbol: "",
    asset_class: "stock",
    exchange: "",
    quantity: "",
    average_price: "",
    currency: "",
    acquired_at: today(),
    note: "",
  };
}

function emptyDividend() {
  return {
    symbol: "",
    amount: "",
    tax_withheld: "",
    currency: "JPY",
    paid_at: today(),
    note: "",
  };
}

/**
 * Entering and reviewing what the user actually owns.
 *
 * The cost currency is a field rather than a derived value. It defaults from
 * the exchange server-side, but someone may have bought a US listing through
 * a yen-settled account and know their cost in yen — deriving it would
 * restate their cost basis without telling them.
 */
export const RealHoldingsPanel: React.FC<Props> = ({
  signedIn,
  locale,
  labels,
  onSelectSymbol,
}) => {
  const [portfolio, setPortfolio] = useState<RealPortfolio | null>(null);
  const [form, setForm] = useState<ReturnType<typeof emptyHolding> | null>(null);
  const [dividendForm, setDividendForm] = useState<ReturnType<
    typeof emptyDividend
  > | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(async () => {
    if (!signedIn) return;
    try {
      setPortfolio(await fetchRealPortfolio());
      setError(null);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    }
  }, [signedIn]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const money = (value: number, currency?: string) => {
    const code = currency ?? portfolio?.base_currency ?? "JPY";
    try {
      return value.toLocaleString(locale, {
        style: "currency",
        currency: code,
        maximumFractionDigits: code === "JPY" || code === "KRW" ? 0 : 2,
      });
    } catch {
      return `${value.toLocaleString(locale)} ${code}`;
    }
  };

  const submitHolding = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!form) return;
    setBusy(true);
    setError(null);
    try {
      await saveHolding({
        id: form.id || undefined,
        symbol: form.symbol,
        asset_class: form.asset_class,
        exchange: form.exchange.trim() || null,
        quantity: Number(form.quantity),
        average_price: Number(form.average_price),
        currency: form.currency || undefined,
        // Midday UTC, so a date chosen in Tokyo does not land on the previous
        // day for the server.
        acquired_at: new Date(`${form.acquired_at}T12:00:00Z`).toISOString(),
        note: form.note,
      });
      setForm(null);
      await reload();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  const submitDividend = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!dividendForm) return;
    setBusy(true);
    setError(null);
    try {
      await saveDividend({
        symbol: dividendForm.symbol,
        amount: Number(dividendForm.amount),
        tax_withheld: Number(dividendForm.tax_withheld || 0),
        currency: dividendForm.currency,
        paid_at: new Date(`${dividendForm.paid_at}T12:00:00Z`).toISOString(),
        note: dividendForm.note,
      });
      setDividendForm(null);
      await reload();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  const removeHolding = async (holding: Holding) => {
    if (!window.confirm(labels.confirmRemove)) return;
    try {
      await deleteHolding(holding.id);
      await reload();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    }
  };

  const removeDividend = async (dividend: Dividend) => {
    if (!window.confirm(labels.confirmRemove)) return;
    try {
      await deleteDividend(dividend.id);
      await reload();
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    }
  };

  const startEdit = (holding: Holding) =>
    setForm({
      id: holding.id,
      symbol: holding.symbol,
      asset_class: holding.asset_class,
      exchange: holding.exchange ?? "",
      quantity: String(holding.quantity),
      average_price: String(holding.average_price),
      currency: holding.currency,
      acquired_at: holding.acquired_at.slice(0, 10),
      note: holding.note ?? "",
    });

  if (!signedIn) {
    return (
      <section className="panel">
        <h2 className="panel__title">{labels.title}</h2>
        <p className="muted">{labels.signInRequired}</p>
      </section>
    );
  }

  const sourceLabel = (source: Holding["source"]) =>
    source === "broker"
      ? labels.sourceBroker
      : source === "exchange"
        ? labels.sourceExchange
        : labels.sourceManual;

  return (
    <section className="panel">
      <h2 className="panel__title">{labels.title}</h2>
      <p className="muted small">{labels.intro}</p>

      {error && <p className="feedback feedback--error">{error}</p>}

      {portfolio && portfolio.holdings.length > 0 && (
        <dl className="stat-grid">
          <div className="stat">
            <dt>{labels.cost}</dt>
            <dd className="mono">{money(portfolio.total_cost)}</dd>
          </div>
          <div className="stat">
            <dt>{labels.value}</dt>
            <dd className="mono">{money(portfolio.total_value)}</dd>
          </div>
          <div className="stat">
            <dt>{labels.pnl}</dt>
            <dd
              className={`mono ${portfolio.total_unrealized_pnl >= 0 ? "up" : "down"}`}
            >
              {money(portfolio.total_unrealized_pnl)}
            </dd>
          </div>
          <div className="stat">
            <dt>{labels.dividends}</dt>
            <dd className="mono">{money(portfolio.total_dividends)}</dd>
          </div>
        </dl>
      )}

      {/* Named rather than quietly excluded: a total that silently omits a
          holding is a total the user cannot reconcile. */}
      {portfolio && portfolio.unpriced.length > 0 && (
        <p className="feedback feedback--warn small">
          {labels.unpricedTitle}: {portfolio.unpriced.join(", ")}
        </p>
      )}

      {portfolio && portfolio.holdings.length === 0 && !form && (
        <p className="muted">{labels.empty}</p>
      )}

      {portfolio && portfolio.holdings.length > 0 && (
        <div className="table-scroll">
          <table className="data-table">
            <thead>
              <tr>
                <th>{labels.symbol}</th>
                <th className="numeric">{labels.quantity}</th>
                <th className="numeric">{labels.averagePrice}</th>
                <th className="numeric">{labels.cost}</th>
                <th className="numeric">{labels.value}</th>
                <th className="numeric">{labels.pnl}</th>
                <th>{labels.acquiredAt}</th>
                <th>{labels.source}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {portfolio.holdings.map((entry) => (
                <tr key={entry.holding.id}>
                  <td>
                    <button
                      type="button"
                      className="link-button"
                      onClick={() =>
                        onSelectSymbol?.(
                          entry.holding.symbol,
                          entry.holding.asset_class,
                          entry.holding.exchange ?? null,
                        )
                      }
                    >
                      {entry.holding.symbol}
                    </button>
                  </td>
                  <td className="numeric mono">
                    {entry.holding.quantity.toLocaleString(locale)}
                  </td>
                  <td className="numeric mono">
                    {money(entry.holding.average_price, entry.holding.currency)}
                  </td>
                  <td className="numeric mono">{money(entry.cost_basis)}</td>
                  <td className="numeric mono">
                    {entry.market_value === null ? "—" : money(entry.market_value)}
                  </td>
                  <td
                    className={`numeric mono ${
                      (entry.unrealized_pnl ?? 0) >= 0 ? "up" : "down"
                    }`}
                  >
                    {entry.unrealized_pnl === null
                      ? "—"
                      : money(entry.unrealized_pnl)}
                    {entry.unrealized_pnl_pct !== null && (
                      <span className="small">
                        {" "}
                        ({entry.unrealized_pnl_pct >= 0 ? "+" : ""}
                        {entry.unrealized_pnl_pct.toFixed(2)}%)
                      </span>
                    )}
                  </td>
                  <td className="small muted">
                    {new Date(entry.holding.acquired_at).toLocaleDateString(locale)}
                  </td>
                  <td className="small muted">
                    {sourceLabel(entry.holding.source)}
                  </td>
                  <td>
                    <button
                      type="button"
                      className="chip"
                      onClick={() => startEdit(entry.holding)}
                    >
                      {labels.edit}
                    </button>{" "}
                    <button
                      type="button"
                      className="chip chip--danger"
                      onClick={() => void removeHolding(entry.holding)}
                    >
                      {labels.remove}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {form ? (
        <form className="form" onSubmit={submitHolding}>
          <div className="form-row">
            <label className="field">
              <span>{labels.symbol}</span>
              <input
                value={form.symbol}
                onChange={(event) =>
                  setForm({ ...form, symbol: event.target.value })
                }
                required
              />
            </label>
            <label className="field">
              <span>{labels.assetClass}</span>
              <select
                value={form.asset_class}
                onChange={(event) =>
                  setForm({ ...form, asset_class: event.target.value })
                }
              >
                {ASSET_CLASSES.map((entry) => (
                  <option key={entry} value={entry}>
                    {entry}
                  </option>
                ))}
              </select>
            </label>
          </div>

          <label className="field">
            <span>{labels.exchange}</span>
            <input
              value={form.exchange}
              placeholder="TSE / NASDAQ"
              onChange={(event) =>
                setForm({ ...form, exchange: event.target.value })
              }
            />
            <span className="muted small">{labels.exchangeHint}</span>
          </label>

          <div className="form-row">
            <label className="field">
              <span>{labels.quantity}</span>
              <input
                type="number"
                step="any"
                min="0"
                value={form.quantity}
                onChange={(event) =>
                  setForm({ ...form, quantity: event.target.value })
                }
                required
              />
            </label>
            <label className="field">
              <span>{labels.averagePrice}</span>
              <input
                type="number"
                step="any"
                min="0"
                value={form.average_price}
                onChange={(event) =>
                  setForm({ ...form, average_price: event.target.value })
                }
                required
              />
            </label>
          </div>

          <div className="form-row">
            <label className="field">
              <span>{labels.currency}</span>
              <select
                value={form.currency}
                onChange={(event) =>
                  setForm({ ...form, currency: event.target.value })
                }
              >
                <option value="">—</option>
                {CURRENCIES.map((entry) => (
                  <option key={entry} value={entry}>
                    {entry}
                  </option>
                ))}
              </select>
              <span className="muted small">{labels.currencyHint}</span>
            </label>
            <label className="field">
              <span>{labels.acquiredAt}</span>
              <input
                type="date"
                max={today()}
                value={form.acquired_at}
                onChange={(event) =>
                  setForm({ ...form, acquired_at: event.target.value })
                }
                required
              />
            </label>
          </div>

          <label className="field">
            <span>{labels.note}</span>
            <input
              value={form.note}
              onChange={(event) => setForm({ ...form, note: event.target.value })}
            />
          </label>

          <div className="form-actions">
            <button type="submit" className="button" disabled={busy}>
              {busy ? labels.saving : labels.save}
            </button>
            <button
              type="button"
              className="button button--ghost"
              onClick={() => setForm(null)}
            >
              {labels.cancel}
            </button>
          </div>
        </form>
      ) : (
        <div className="form-actions">
          <button
            type="button"
            className="button"
            onClick={() => setForm(emptyHolding())}
          >
            {labels.add}
          </button>
          <button
            type="button"
            className="button button--ghost"
            onClick={() => setDividendForm(emptyDividend())}
          >
            {labels.addDividend}
          </button>
        </div>
      )}

      {dividendForm && (
        <form className="form" onSubmit={submitDividend}>
          <h3 className="panel__subtitle">{labels.addDividend}</h3>
          <div className="form-row">
            <label className="field">
              <span>{labels.symbol}</span>
              <input
                value={dividendForm.symbol}
                onChange={(event) =>
                  setDividendForm({ ...dividendForm, symbol: event.target.value })
                }
                required
              />
            </label>
            <label className="field">
              <span>{labels.paidAt}</span>
              <input
                type="date"
                value={dividendForm.paid_at}
                onChange={(event) =>
                  setDividendForm({
                    ...dividendForm,
                    paid_at: event.target.value,
                  })
                }
                required
              />
            </label>
          </div>
          <div className="form-row">
            <label className="field">
              <span>{labels.gross}</span>
              <input
                type="number"
                step="any"
                min="0"
                value={dividendForm.amount}
                onChange={(event) =>
                  setDividendForm({ ...dividendForm, amount: event.target.value })
                }
                required
              />
            </label>
            <label className="field">
              <span>{labels.taxWithheld}</span>
              <input
                type="number"
                step="any"
                min="0"
                value={dividendForm.tax_withheld}
                onChange={(event) =>
                  setDividendForm({
                    ...dividendForm,
                    tax_withheld: event.target.value,
                  })
                }
              />
            </label>
            <label className="field">
              <span>{labels.currency}</span>
              <select
                value={dividendForm.currency}
                onChange={(event) =>
                  setDividendForm({
                    ...dividendForm,
                    currency: event.target.value,
                  })
                }
              >
                {CURRENCIES.map((entry) => (
                  <option key={entry} value={entry}>
                    {entry}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="form-actions">
            <button type="submit" className="button" disabled={busy}>
              {busy ? labels.saving : labels.save}
            </button>
            <button
              type="button"
              className="button button--ghost"
              onClick={() => setDividendForm(null)}
            >
              {labels.cancel}
            </button>
          </div>
        </form>
      )}

      <h3 className="panel__subtitle">{labels.dividends}</h3>
      {!portfolio || portfolio.dividends.length === 0 ? (
        <p className="muted small">{labels.noDividends}</p>
      ) : (
        <div className="table-scroll">
          <table className="data-table">
            <thead>
              <tr>
                <th>{labels.symbol}</th>
                <th className="numeric">{labels.gross}</th>
                <th className="numeric">{labels.taxWithheld}</th>
                <th className="numeric">{labels.net}</th>
                <th>{labels.paidAt}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {portfolio.dividends.map((entry) => (
                <tr key={entry.id}>
                  <td>{entry.symbol}</td>
                  <td className="numeric mono">
                    {money(entry.amount, entry.currency)}
                  </td>
                  <td className="numeric mono">
                    {money(entry.tax_withheld, entry.currency)}
                  </td>
                  {/* Derived, never stored: a stored net and a stored gross
                      can disagree, and then neither can be trusted. */}
                  <td className="numeric mono">
                    {money(entry.amount - entry.tax_withheld, entry.currency)}
                  </td>
                  <td className="small muted">
                    {new Date(entry.paid_at).toLocaleDateString(locale)}
                  </td>
                  <td>
                    <button
                      type="button"
                      className="chip chip--danger"
                      onClick={() => void removeDividend(entry)}
                    >
                      {labels.remove}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
};
