import React, { useCallback, useEffect, useState } from "react";

import {
  CryptoTransaction,
  deleteTransaction,
  deleteVenue,
  formatQuantity,
  listTransactions,
} from "../../services/crypto";

interface TransactionsPanelProps {
  signedIn: boolean;
  reloadKey?: number;
  labels: Record<string, string>;
  onChanged: () => void;
}

/**
 * The history every figure is derived from.
 *
 * A row carrying a warning is shown with it: an unpaired ledger row was valued
 * at a market price rather than what was actually paid, and that difference
 * belongs next to the row rather than in a footnote nobody reads.
 */
export const TransactionsPanel: React.FC<TransactionsPanelProps> = ({
  signedIn,
  reloadKey,
  labels,
  onChanged,
}) => {
  const [transactions, setTransactions] = useState<CryptoTransaction[]>([]);
  const [total, setTotal] = useState(0);
  const [venues, setVenues] = useState<string[]>([]);
  const [assets, setAssets] = useState<string[]>([]);
  const [availableYears, setAvailableYears] = useState<number[]>([]);

  const [year, setYear] = useState<number | "">("");
  const [venue, setVenue] = useState("");
  const [asset, setAsset] = useState("");

  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    if (!signedIn) {
      setTransactions([]);
      return;
    }
    setBusy(true);
    listTransactions({
      year: year === "" ? undefined : year,
      venue: venue || undefined,
      asset: asset || undefined,
      limit: 200,
    })
      .then((response) => {
        setTransactions(response.transactions);
        setTotal(response.total);
        setVenues(response.venues);
        setAssets(response.assets);
        setAvailableYears(response.years);
        setError(null);
      })
      .catch((problem) =>
        setError(problem instanceof Error ? problem.message : String(problem)),
      )
      .finally(() => setBusy(false));
  }, [signedIn, year, venue, asset]);

  useEffect(load, [load, reloadKey]);

  if (!signedIn) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted small">{labels.signInFirst}</p>
      </section>
    );
  }

  const remove = async (id: string) => {
    setBusy(true);
    try {
      await deleteTransaction(id);
      load();
      onChanged();
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  };

  const undoImport = async (which: string) => {
    setBusy(true);
    try {
      const result = await deleteVenue(which);
      setError(null);
      setVenue("");
      load();
      onChanged();
      // Said plainly: removing an import is destructive and the count is the
      // only confirmation of how much went.
      setError(`${labels.removed}: ${result.removed}`);
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel transactions-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        <span className="muted small">
          {transactions.length} / {total}
        </span>
      </header>

      <div className="filter-row">
        <select
          value={year}
          onChange={(event) =>
            setYear(event.target.value === "" ? "" : Number(event.target.value))
          }
        >
          <option value="">{labels.allYears}</option>
          {availableYears.map((value) => (
            <option key={value} value={value}>
              {value}
            </option>
          ))}
        </select>

        <select value={venue} onChange={(event) => setVenue(event.target.value)}>
          <option value="">{labels.allVenues}</option>
          {venues.map((value) => (
            <option key={value} value={value}>
              {value}
            </option>
          ))}
        </select>

        <select value={asset} onChange={(event) => setAsset(event.target.value)}>
          <option value="">{labels.allAssets}</option>
          {assets.map((value) => (
            <option key={value} value={value}>
              {value}
            </option>
          ))}
        </select>

        {venue && (
          <button
            type="button"
            className="chip chip--small"
            onClick={() => undoImport(venue)}
            disabled={busy}
          >
            {labels.undoImport}
          </button>
        )}
      </div>

      {busy && transactions.length === 0 && (
        <p className="muted small">{labels.loading}</p>
      )}
      {!busy && transactions.length === 0 && (
        <p className="muted small">{labels.empty}</p>
      )}

      {transactions.length > 0 && (
        <div className="tx-scroll">
          <table className="tx-table">
            <thead>
              <tr>
                <th>{labels.when}</th>
                <th>{labels.type}</th>
                <th>{labels.amount}</th>
                <th>{labels.venue}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {transactions.map((transaction) => (
                <tr key={transaction.id}>
                  <td className="muted">
                    {transaction.timestamp.slice(0, 16).replace("T", " ")}
                  </td>
                  <td>{labels[`kind_${transaction.kind}`] ?? transaction.kind}</td>
                  <td>
                    {formatQuantity(transaction.base_amount)} {transaction.base_asset}
                    {transaction.quote_asset && (
                      <span className="muted">
                        {" → "}
                        {formatQuantity(transaction.quote_amount)}{" "}
                        {transaction.quote_asset}
                      </span>
                    )}
                    {/* A row valued from a market price rather than a receipt
                        says so here, next to the number it affects. */}
                    {transaction.warnings && transaction.warnings.length > 0 && (
                      <span
                        className="down small"
                        title={transaction.warnings.join(" ")}
                      >
                        {" "}
                        ⚠
                      </span>
                    )}
                  </td>
                  <td className="muted small">{transaction.venue.label}</td>
                  <td>
                    <button
                      type="button"
                      className="chip chip--small"
                      onClick={() => remove(transaction.id)}
                      disabled={busy}
                      aria-label={labels.delete}
                    >
                      ×
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {error && <p className="muted small">{error}</p>}
    </section>
  );
};
