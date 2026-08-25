import React, { useCallback, useEffect, useState } from "react";

import { getLedger, getPortfolio, getReport } from "../../services/crypto";
import type { AnnualReport, LedgerResult, Portfolio } from "../../services/crypto";
import { TaxCharts, type TaxChartLabels } from "./TaxCharts";

export interface CryptoChartsLabels extends TaxChartLabels {
  title: string;
  signInRequired: string;
  loading: string;
}

interface Props {
  signedIn: boolean;
  locale: string;
  /** Content language for the report headline the API composes. */
  language: string;
  reloadKey: number;
  labels: CryptoChartsLabels;
}

/**
 * The crypto figures, drawn.
 *
 * Loads its own data rather than taking it from the table panels: the charts
 * and the tables answer different questions and are read at different times,
 * and coupling them would make one wait for the other.
 */
export const CryptoChartsPanel: React.FC<Props> = ({
  signedIn,
  locale,
  language,
  reloadKey,
  labels,
}) => {
  const [ledger, setLedger] = useState<LedgerResult | null>(null);
  const [report, setReport] = useState<AnnualReport | null>(null);
  const [portfolio, setPortfolio] = useState<Portfolio | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!signedIn) return;
    setLoading(true);
    setError(null);
    try {
      const [ledgerResult, portfolioResult] = await Promise.all([
        getLedger(),
        getPortfolio(),
      ]);
      setLedger(ledgerResult.result);
      setPortfolio(portfolioResult);

      // The most recent year with anything in it, so the per-asset chart is
      // not blank every January.
      const years = ledgerResult.result.years;
      const latest = years[years.length - 1]?.report.year;
      setReport(latest ? (await getReport(latest, language)).report : null);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setLoading(false);
    }
  }, [signedIn, language]);

  useEffect(() => {
    void load();
  }, [load, reloadKey]);

  if (!signedIn) {
    return (
      <section className="panel">
        <h2 className="panel__title">{labels.title}</h2>
        <p className="muted">{labels.signInRequired}</p>
      </section>
    );
  }

  return (
    <section className="panel">
      <h2 className="panel__title">{labels.title}</h2>
      {error && <p className="feedback feedback--error">{error}</p>}
      {loading && !ledger ? (
        <p className="muted">{labels.loading}</p>
      ) : (
        <TaxCharts
          ledger={ledger}
          report={report}
          positions={portfolio?.positions ?? []}
          unpriced={portfolio?.unpriced ?? []}
          locale={locale}
          labels={labels}
        />
      )}
    </section>
  );
};
