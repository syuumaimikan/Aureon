import React, { useState } from "react";

import {
  ApiError,
  fetchBacktest,
  type BacktestResponse,
  type Timeframe,
} from "../../services/trading";
import type { SelectedInstrument } from "./SymbolSearch";

interface BacktestPanelProps {
  instrument: SelectedInstrument;
  timeframe: Timeframe;
  model: string;
  labels: {
    title: string;
    run: string;
    running: string;
    hint: string;
    totalReturn: string;
    winRate: string;
    maxDrawdown: string;
    directionalAccuracy: string;
    profitFactor: string;
    sharpe: string;
    trades: string;
    coverage: string;
    costs: string;
    verdictGood: string;
    verdictBad: string;
  };
}

function percent(value: number, digits = 2): string {
  return `${value >= 0 ? "+" : ""}${(value * 100).toFixed(digits)}%`;
}

/**
 * Runs the same model over past bars and reports what it would have done.
 *
 * The backend applies fees and slippage, so the returns shown here are net of
 * costs — a gross-return backtest reliably looks profitable and reliably is
 * not, which is exactly the trap this panel exists to avoid.
 */
export const BacktestPanel: React.FC<BacktestPanelProps> = ({
  instrument,
  timeframe,
  model,
  labels,
}) => {
  const [result, setResult] = useState<BacktestResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setResult(
        await fetchBacktest({
          symbol: instrument.symbol,
          assetClass: instrument.assetClass,
          exchange: instrument.exchange,
          timeframe,
          limit: 300,
          model,
        }),
      );
    } catch (caught) {
      setResult(null);
      setError(caught instanceof ApiError ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel backtest-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        {result && (
          <span className={result.result.total_return >= 0 ? "up" : "down"}>
            {percent(result.result.total_return)}
          </span>
        )}
      </header>

      <p className="muted small">{labels.hint}</p>

      <button
        type="button"
        className="secondary-button"
        disabled={busy}
        onClick={run}
      >
        {busy ? labels.running : `${labels.run} · ${instrument.symbol} ${timeframe.toUpperCase()}`}
      </button>

      {error && <p className="feedback feedback--error">{error}</p>}

      {result && (
        <>
          <dl className="stat-list stat-list--compact">
            <div>
              <dt>{labels.totalReturn}</dt>
              <dd
                className={`mono ${result.result.total_return >= 0 ? "up" : "down"}`}
              >
                {percent(result.result.total_return)}
              </dd>
            </div>
            <div>
              <dt>{labels.winRate}</dt>
              <dd className="mono">
                {(result.result.win_rate * 100).toFixed(1)}%
              </dd>
            </div>
            <div>
              <dt>{labels.maxDrawdown}</dt>
              <dd className="mono down">
                {percent(result.result.max_drawdown)}
              </dd>
            </div>
            <div>
              <dt>{labels.directionalAccuracy}</dt>
              <dd className="mono">
                {(result.result.directional_accuracy * 100).toFixed(1)}%
              </dd>
            </div>
            <div>
              <dt>{labels.profitFactor}</dt>
              <dd className="mono">
                {result.result.profit_factor.toFixed(2)}
              </dd>
            </div>
            <div>
              <dt>{labels.sharpe}</dt>
              <dd className="mono">{result.result.sharpe_ratio.toFixed(2)}</dd>
            </div>
            <div>
              <dt>{labels.trades}</dt>
              <dd className="mono">{result.result.trades.length}</dd>
            </div>
            <div>
              <dt>{labels.coverage}</dt>
              <dd className="mono">
                {(result.result.signal_coverage * 100).toFixed(0)}%
              </dd>
            </div>
          </dl>

          <p className="muted small">
            {labels.costs}: {result.result.fee_bps}bps +{" "}
            {result.result.slippage_bps}bps
          </p>

          <div
            className={`verdict verdict--${result.result.total_return > 0 ? "ok" : "blocked"}`}
          >
            <span>
              {result.result.total_return > 0
                ? labels.verdictGood
                : labels.verdictBad}
            </span>
          </div>
        </>
      )}
    </section>
  );
};
