import React, { useCallback, useEffect, useState } from "react";

import {
  Portfolio,
  Simulation,
  formatAmount,
  formatQuantity,
  getPortfolio,
  simulate,
} from "../../services/crypto";

interface CryptoPortfolioPanelProps {
  signedIn: boolean;
  locale: string;
  reloadKey?: number;
  labels: Record<string, string>;
}

/**
 * What is held, what it cost, and what selling it would do.
 *
 * Book cost and market value are shown side by side rather than merged,
 * because one is a fact and the other an estimate. An asset that could not be
 * priced is listed with a reason rather than valued at zero — a total that
 * silently omits a holding reads as a smaller portfolio rather than an
 * incomplete one.
 */
export const CryptoPortfolioPanel: React.FC<CryptoPortfolioPanelProps> = ({
  signedIn,
  locale,
  reloadKey,
  labels,
}) => {
  const [portfolio, setPortfolio] = useState<Portfolio | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [simulateAsset, setSimulateAsset] = useState("");
  const [simulateAmount, setSimulateAmount] = useState("");
  const [outcome, setOutcome] = useState<Simulation | null>(null);

  const load = useCallback(() => {
    if (!signedIn) {
      setPortfolio(null);
      return;
    }
    setBusy(true);
    getPortfolio()
      .then((result) => {
        setPortfolio(result);
        setError(null);
        if (!simulateAsset && result.positions.length > 0) {
          setSimulateAsset(result.positions[0].asset);
        }
      })
      .catch((problem) =>
        setError(problem instanceof Error ? problem.message : String(problem)),
      )
      .finally(() => setBusy(false));
    // `simulateAsset` is deliberately absent: seeding it must not re-fetch.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signedIn]);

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

  const money = (value: string | null | undefined) =>
    `${formatAmount(value, locale)} ${portfolio?.base_currency ?? ""}`;

  const runSimulation = async () => {
    if (!simulateAsset) return;
    setBusy(true);
    setError(null);
    setOutcome(null);
    try {
      setOutcome(
        await simulate({
          asset: simulateAsset,
          // Empty means the whole position, which is what the engine assumes.
          quantity: simulateAmount.trim() || undefined,
        }),
      );
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel crypto-portfolio">
      <header className="panel__header">
        <h3>{labels.title}</h3>
      </header>

      {busy && !portfolio && <p className="muted small">{labels.loading}</p>}

      {portfolio && portfolio.positions.length === 0 && (
        <p className="muted small">{labels.empty}</p>
      )}

      {portfolio && portfolio.positions.length > 0 && (
        <>
          <dl className="figure-grid">
            <div>
              <dt>{labels.cost}</dt>
              <dd>{money(portfolio.total_cost)}</dd>
            </div>
            <div>
              <dt>{labels.value}</dt>
              <dd>{money(portfolio.total_value)}</dd>
            </div>
            <div>
              <dt>{labels.unrealised}</dt>
              <dd className={Number(portfolio.total_unrealized) < 0 ? "down" : "up"}>
                {money(portfolio.total_unrealized)}
              </dd>
            </div>
          </dl>

          {/* Never let an incomplete total pass as a complete one. */}
          {portfolio.unpriced.length > 0 && (
            <p className="down small">
              {labels.unpricedWarning}: {portfolio.unpriced.join(", ")}
            </p>
          )}

          <table className="tx-table">
            <thead>
              <tr>
                <th>{labels.asset}</th>
                <th>{labels.quantity}</th>
                <th>{labels.unitCost}</th>
                <th>{labels.marketValue}</th>
              </tr>
            </thead>
            <tbody>
              {portfolio.positions.map((position) => (
                <tr key={position.asset}>
                  <td>{position.asset}</td>
                  <td>{formatQuantity(position.quantity)}</td>
                  <td className="muted">{money(position.unit_cost)}</td>
                  <td>
                    {position.value == null ? (
                      <span className="muted" title={position.note ?? ""}>
                        {labels.noPrice}
                      </span>
                    ) : (
                      <span
                        className={Number(position.unrealized) < 0 ? "down" : "up"}
                      >
                        {money(position.value)}
                      </span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>

          <h4>{labels.simulateTitle}</h4>
          <p className="muted small">{labels.simulateHint}</p>
          <div className="builder-grid">
            <select
              value={simulateAsset}
              onChange={(event) => setSimulateAsset(event.target.value)}
            >
              {portfolio.positions.map((position) => (
                <option key={position.asset} value={position.asset}>
                  {position.asset}
                </option>
              ))}
            </select>
            <input
              type="text"
              value={simulateAmount}
              placeholder={labels.wholePosition}
              onChange={(event) => setSimulateAmount(event.target.value)}
            />
            <button
              type="button"
              className="chip"
              onClick={runSimulation}
              disabled={busy}
            >
              {busy ? labels.working : labels.simulateAction}
            </button>
          </div>

          {outcome && (
            <div
              className={`verdict verdict--${Number(outcome.gain) < 0 ? "blocked" : "ok"}`}
            >
              <strong>
                {labels.wouldSell} {formatQuantity(outcome.quantity)} {outcome.asset}
              </strong>
              <dl className="figure-grid">
                <div>
                  <dt>{labels.proceeds}</dt>
                  <dd>{money(outcome.proceeds)}</dd>
                </div>
                <div>
                  <dt>{labels.costBasis}</dt>
                  <dd>{money(outcome.cost)}</dd>
                </div>
                <div>
                  <dt>{labels.gain}</dt>
                  <dd className={Number(outcome.gain) < 0 ? "down" : "up"}>
                    {money(outcome.gain)}
                  </dd>
                </div>
              </dl>
              <p className="muted small">
                {labels.yearTotal}: {money(outcome.taxable_before)} →{" "}
                {money(outcome.taxable_after)}
              </p>
              {/* The figure looks exact and is not. Always said. */}
              <ul className="driver-list">
                {outcome.caveats.map((caveat) => (
                  <li key={caveat}>{caveat}</li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}

      {error && <p className="down small">{error}</p>}
    </section>
  );
};
