import React, { useState } from "react";

import { LineChart, type LineSeries } from "../charts/LineChart";
import {
  ApiError,
  fetchArena,
  type ArenaResponse,
  type Timeframe,
} from "../../services/trading";
import type { SelectedInstrument } from "./SymbolSearch";

export interface ArenaLabels {
  title: string;
  run: string;
  running: string;
  hint: string;
  contestant: string;
  final: string;
  return: string;
  maxDrawdown: string;
  trades: string;
  winRate: string;
  holding: string;
  curves: string;
  period: string;
  stake: string;
  beatHolding: string;
  noneBeatHolding: string;
  empty: string;
}

interface Props {
  instrument: SelectedInstrument;
  timeframe: Timeframe;
  locale: string;
  labels: ArenaLabels;
}

/** Distinct enough to tell six lines apart, and stable per rank. */
const COLOURS = [
  "#f0b90b",
  "#5b8def",
  "#26a69a",
  "#ef5350",
  "#ab47bc",
  "#8d99ae",
];

/** Signed, for a return: the direction is the point. */
function signedPercent(value: number, digits = 2): string {
  return `${value >= 0 ? "+" : ""}${(value * 100).toFixed(digits)}%`;
}

/**
 * Unsigned, for a rate or a drawdown.
 *
 * A win rate of "+50%" reads as an improvement of fifty points rather than as
 * half. A drawdown is already negative where it exists, and a flat run
 * rendering as "+0.00%" in the loss colour says the opposite of what happened.
 */
function plainPercent(value: number, digits = 2): string {
  return `${(value * 100).toFixed(digits)}%`;
}

/**
 * Every model trading the same tape, ranked by what it ended with.
 *
 * # Buy-and-hold is a row in the table, not a footnote
 *
 * The backend enters it as a contestant and it is rendered like any other. A
 * leaderboard that lists only the models implies one of them was worth
 * running, and on a rising instrument holding usually wins. When it does, it
 * sits in first place and the summary line says so outright.
 *
 * # Drawdown sits beside the ranking
 *
 * The ranking is on final equity, because that is the question being asked.
 * But a model can finish first by taking one huge position, so the drawdown
 * it took to get there is on the same row rather than a click away.
 */
export const ArenaPanel: React.FC<Props> = ({
  instrument,
  timeframe,
  locale,
  labels,
}) => {
  const [result, setResult] = useState<ArenaResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setResult(
        await fetchArena({
          symbol: instrument.symbol,
          assetClass: instrument.assetClass,
          exchange: instrument.exchange,
          timeframe,
          limit: 300,
        }),
      );
    } catch (caught) {
      setResult(null);
      setError(caught instanceof ApiError ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  const money = (value: number) => {
    try {
      return value.toLocaleString(locale, {
        style: "currency",
        currency: "JPY",
        maximumFractionDigits: 0,
      });
    } catch {
      return Math.round(value).toLocaleString(locale);
    }
  };

  const date = (value: string) => {
    const parsed = Date.parse(value);
    return Number.isFinite(parsed)
      ? new Date(parsed).toLocaleDateString(locale)
      : value;
  };

  const series: LineSeries[] =
    result?.entries.map((entry, index) => ({
      label: entry.is_benchmark ? labels.holding : entry.display_name,
      colour: COLOURS[index % COLOURS.length],
      points: entry.equity_curve
        .map((point) => ({
          time: Date.parse(point.timestamp),
          value: point.equity,
        }))
        .filter((point) => Number.isFinite(point.time)),
    })) ?? [];

  return (
    <section className="panel arena-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        <button type="button" onClick={run} disabled={busy}>
          {busy ? labels.running : labels.run}
        </button>
      </header>

      <p className="muted small">{labels.hint}</p>
      {error && <p className="error small">{error}</p>}

      {!result && !busy && !error && <p className="muted small">{labels.empty}</p>}

      {result && (
        <>
          <p className="muted small">
            {labels.period} {date(result.started_at)} – {date(result.ended_at)} ·{" "}
            {labels.stake} {money(result.starting_capital)}
          </p>

          {/* Stated outright rather than left to be inferred from the table:
              it is the only question that decides whether running any of
              these was worth it. */}
          <p
            className={`small ${result.any_model_beat_holding ? "up" : "down"}`}
          >
            {result.any_model_beat_holding
              ? labels.beatHolding
              : labels.noneBeatHolding}
          </p>

          <div className="table-scroll">
            <table className="data-table">
              <thead>
                <tr>
                  <th>#</th>
                  <th>{labels.contestant}</th>
                  <th className="numeric">{labels.final}</th>
                  <th className="numeric">{labels.return}</th>
                  <th className="numeric">{labels.maxDrawdown}</th>
                  <th className="numeric">{labels.trades}</th>
                  <th className="numeric">{labels.winRate}</th>
                </tr>
              </thead>
              <tbody>
                {result.entries.map((entry, index) => (
                  <tr
                    key={entry.key}
                    className={entry.is_benchmark ? "benchmark-row" : undefined}
                  >
                    <td>{entry.rank}</td>
                    <td>
                      <span
                        className="swatch"
                        style={{ background: COLOURS[index % COLOURS.length] }}
                        aria-hidden="true"
                      />
                      {entry.is_benchmark ? labels.holding : entry.display_name}
                    </td>
                    <td className="numeric mono">{money(entry.final_equity)}</td>
                    <td
                      className={`numeric mono ${entry.total_return >= 0 ? "up" : "down"}`}
                    >
                      {signedPercent(entry.total_return)}
                    </td>
                    <td
                      className={`numeric mono ${entry.max_drawdown < 0 ? "down" : ""}`}
                    >
                      {plainPercent(entry.max_drawdown)}
                    </td>
                    <td className="numeric mono">{entry.trades}</td>
                    <td className="numeric mono">
                      {entry.trades === 0 ? "—" : plainPercent(entry.win_rate, 0)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          <h4>{labels.curves}</h4>
          <LineChart
            series={series}
            locale={locale}
            format={money}
            baseline={result.starting_capital}
            baselineLabel={labels.stake}
            empty={labels.empty}
          />
        </>
      )}
    </section>
  );
};
