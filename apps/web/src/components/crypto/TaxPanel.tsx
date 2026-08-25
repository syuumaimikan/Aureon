import React, { useCallback, useEffect, useState } from "react";

import {
  AnnualReport,
  LedgerSettings,
  exportUrl,
  formatAmount,
  formatQuantity,
  getLedger,
  getReport,
  getSettings,
  updateSettings,
} from "../../services/crypto";

interface TaxPanelProps {
  signedIn: boolean;
  language: string;
  locale: string;
  /** Changes when the history does, so the figures reload. */
  reloadKey?: number;
  labels: Record<string, string>;
}

/**
 * The year-by-year figures.
 *
 * Three things are always visible, because a tax number without them cannot be
 * checked: which cost-basis method produced it, what was carried in from the
 * previous year, and anything that could not be computed. The last is a
 * blocking state rather than a footnote — a total that quietly excluded a
 * transaction is worse than no total.
 */
export const TaxPanel: React.FC<TaxPanelProps> = ({
  signedIn,
  language,
  locale,
  reloadKey,
  labels,
}) => {
  const [years, setYears] = useState<AnnualReport[]>([]);
  const [settings, setSettings] = useState<LedgerSettings | null>(null);
  const [methods, setMethods] = useState<
    Array<{ id: string; name_ja: string; is_default: boolean }>
  >([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [downloadUrl, setDownloadUrl] = useState<string>("");
  const [headline, setHeadline] = useState<string>("");

  const load = useCallback(() => {
    if (!signedIn) {
      setYears([]);
      return;
    }
    setBusy(true);
    Promise.all([getLedger(), getSettings()])
      .then(([ledger, config]) => {
        const reports = ledger.result.years.map((entry) => entry.report);
        setYears(reports);
        setSettings(config.settings);
        setMethods(config.methods);
        // Default to the most recent year, which is what a user opens this for.
        setSelected(
          (current) =>
            current ?? reports[reports.length - 1]?.year ?? null,
        );
        setError(null);
      })
      .catch((problem) =>
        setError(problem instanceof Error ? problem.message : String(problem)),
      )
      .finally(() => setBusy(false));
  }, [signedIn]);

  useEffect(load, [load, reloadKey]);

  useEffect(() => {
    if (selected == null) return;
    exportUrl(selected, "realized")
      .then(setDownloadUrl)
      .catch(() => setDownloadUrl(""));
    // The one-line summary is composed by the server, in the requested
    // language, and states the method — so it is fetched rather than
    // reassembled here where the two could drift apart.
    getReport(selected, language)
      .then((response) => setHeadline(response.headline))
      .catch(() => setHeadline(""));
  }, [selected, language]);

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

  const report = years.find((entry) => entry.year === selected) ?? null;

  const changeMethod = async (method: string) => {
    setBusy(true);
    try {
      await updateSettings({ method });
      load();
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  };

  const money = (value: string | null | undefined) =>
    `${formatAmount(value, locale)} ${report?.base_currency ?? ""}`;

  return (
    <section className="panel tax-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        {years.length > 0 && (
          <select
            value={selected ?? ""}
            onChange={(event) => setSelected(Number(event.target.value))}
          >
            {years.map((entry) => (
              <option key={entry.year} value={entry.year}>
                {entry.year}
              </option>
            ))}
          </select>
        )}
      </header>

      {/* The method is not a preference — it is a filed election, and the same
          trades give different figures under each. So it is stated, not
          buried in a settings screen. */}
      {settings && (
        <label className="builder-full">
          {labels.method}
          <select
            value={settings.method}
            onChange={(event) => changeMethod(event.target.value)}
            disabled={busy}
          >
            {methods.map((method) => (
              <option key={method.id} value={method.id}>
                {method.name_ja}
                {method.is_default ? ` (${labels.ntaDefault})` : ""}
              </option>
            ))}
          </select>
        </label>
      )}
      <p className="muted small">{labels.methodHint}</p>

      {busy && years.length === 0 && <p className="muted small">{labels.loading}</p>}
      {!busy && years.length === 0 && <p className="muted small">{labels.noHistory}</p>}

      {report && (
        <>
          {report.unresolved.length > 0 && (
            <div className="verdict verdict--blocked">
              <strong>{labels.cannotFile}</strong>
              <ul className="driver-list">
                {report.unresolved.slice(0, 6).map((line) => (
                  <li key={line}>{line}</li>
                ))}
              </ul>
            </div>
          )}

          {headline && <p className="tax-headline">{headline}</p>}

          <dl className="figure-grid">
            <div>
              <dt>{labels.realized}</dt>
              <dd className={Number(report.realized_gain) < 0 ? "down" : "up"}>
                {money(report.realized_gain)}
              </dd>
            </div>
            <div>
              <dt>{labels.income}</dt>
              <dd>{money(report.income)}</dd>
            </div>
            <div>
              <dt>{labels.taxable}</dt>
              <dd className="figure-grid__total">{money(report.taxable_total)}</dd>
            </div>
            <div>
              <dt>{labels.disposals}</dt>
              <dd>{report.disposals}</dd>
            </div>
          </dl>

          {report.warnings.map((warning) => (
            <p key={warning} className="muted small">
              {warning}
            </p>
          ))}

          {report.by_asset.length > 0 && (
            <>
              <h4>{labels.byAsset}</h4>
              <table className="tx-table">
                <tbody>
                  {report.by_asset.map((row) => (
                    <tr key={row.asset}>
                      <td>{row.asset}</td>
                      <td className={Number(row.gain) < 0 ? "down" : "up"}>
                        {money(row.gain)}
                      </td>
                      <td className="muted">{row.disposals}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}

          {report.by_venue.length > 0 && (
            <>
              <h4>{labels.byVenue}</h4>
              <table className="tx-table">
                <tbody>
                  {report.by_venue.map((row) => (
                    <tr key={row.venue}>
                      <td>{row.venue}</td>
                      <td className={Number(row.gain) < 0 ? "down" : "up"}>
                        {money(row.gain)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}

          {/* What was carried in. Without it, a year's gain is overstated by
              everything unrealised at its start — so it is shown, not implied. */}
          {Object.keys(report.opening_holdings).length > 0 && (
            <>
              <h4>{labels.carriedIn}</h4>
              <table className="tx-table">
                <tbody>
                  {Object.values(report.opening_holdings).map((holding) => (
                    <tr key={holding.asset}>
                      <td>{holding.asset}</td>
                      <td>{formatQuantity(holding.quantity)}</td>
                      <td className="muted">{money(holding.cost)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}

          <div className="bot-card__meta">
            {downloadUrl && (
              <a className="chip" href={downloadUrl} download>
                {labels.exportWorking}
              </a>
            )}
          </div>
          <p className="muted small">{labels.notAdvice}</p>
        </>
      )}

      {error && <p className="down small">{error}</p>}
    </section>
  );
};
