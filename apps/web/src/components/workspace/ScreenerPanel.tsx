import React, { useCallback, useState } from "react";

import {
  asNumber,
  asPercent,
  runScan,
  runScreen,
  SCREEN_PRESETS,
  type ScannerResponse,
  type ScreenerResponse,
  type ScreenPreset,
} from "../../services/screener";
import type { Timeframe } from "../../services/trading";

export interface ScreenerPanelLabels {
  title: string;
  screenTab: string;
  scanTab: string;
  venue: string;
  allVenues: string;
  run: string;
  running: string;
  filters: string;
  filtersHint: string;
  empty: string;
  scanEmpty: string;
  examined: string;
  matched: string;
  unavailable: string;
  unavailableHint: string;
  benchmark: string;
  columns: Record<string, string>;
  presets: Record<string, string>;
  signals: Record<string, string>;
}

interface ScreenerPanelProps {
  labels: ScreenerPanelLabels;
  locale: string;
  timeframe: Timeframe;
  onSelectSymbol: (
    symbol: string,
    assetClass: string,
    exchange: string | null,
  ) => void;
}

const VENUES = ["tse", "us", "crypto"] as const;

/**
 * The screener and the scanner, as two tabs of one panel.
 *
 * Neither runs on mount, and neither polls. A run is dozens of upstream
 * requests, so it happens when someone asks for it — an idle sidebar panel
 * quietly screening the market every thirty seconds is how a data provider
 * decides to rate-limit an application.
 */
export const ScreenerPanel: React.FC<ScreenerPanelProps> = ({
  labels,
  locale,
  timeframe,
  onSelectSymbol,
}) => {
  const [mode, setMode] = useState<"screen" | "scan">("screen");
  const [venue, setVenue] = useState<string>("us");
  const [preset, setPreset] = useState<ScreenPreset>(SCREEN_PRESETS[0]);
  const [filters, setFilters] = useState(SCREEN_PRESETS[0].filters);
  const [screen, setScreen] = useState<ScreenerResponse | null>(null);
  const [scan, setScan] = useState<ScannerResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const choosePreset = useCallback((next: ScreenPreset) => {
    setPreset(next);
    setFilters(next.filters);
  }, []);

  const run = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      if (mode === "screen") {
        setScreen(
          await runScreen({
            venue,
            timeframe,
            filters,
            sortBy: preset.sortBy,
            ascending: preset.ascending,
          }),
        );
      } else {
        setScan(await runScan({ venue, timeframe }));
      }
    } catch (cause) {
      // The server's own message names the bad field or comparison, which is
      // far more useful than "request failed".
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  }, [mode, venue, timeframe, filters, preset]);

  const unavailable =
    (mode === "screen" ? screen?.unavailable : scan?.unavailable) ?? [];

  return (
    <section className="panel screener">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        <div className="chip-row">
          <button
            type="button"
            className={`chip ${mode === "screen" ? "chip--active" : ""}`}
            onClick={() => setMode("screen")}
          >
            {labels.screenTab}
          </button>
          <button
            type="button"
            className={`chip ${mode === "scan" ? "chip--active" : ""}`}
            onClick={() => setMode("scan")}
          >
            {labels.scanTab}
          </button>
        </div>
      </header>

      <label className="field field--inline">
        <span>{labels.venue}</span>
        <select value={venue} onChange={(event) => setVenue(event.target.value)}>
          {VENUES.map((entry) => (
            <option key={entry} value={entry}>
              {entry.toUpperCase()}
            </option>
          ))}
        </select>
      </label>

      {mode === "screen" && (
        <>
          <div className="chip-row">
            {SCREEN_PRESETS.map((entry) => (
              <button
                key={entry.id}
                type="button"
                className={`chip ${preset.id === entry.id ? "chip--active" : ""}`}
                onClick={() => choosePreset(entry)}
              >
                {labels.presets[entry.id] ?? entry.id}
              </button>
            ))}
          </div>

          <label className="field">
            <span>{labels.filters}</span>
            <input
              value={filters}
              onChange={(event) => setFilters(event.target.value)}
              spellCheck={false}
            />
          </label>
          <p className="muted small">{labels.filtersHint}</p>
        </>
      )}

      <button type="button" className="button" onClick={run} disabled={busy}>
        {busy ? labels.running : labels.run}
      </button>

      {error && <p className="feedback feedback--error">{error}</p>}

      {mode === "screen" && screen && (
        <>
          <p className="muted small">
            {labels.examined}: {screen.examined} · {labels.matched}:{" "}
            {screen.matched}
          </p>
          {screen.rows.length === 0 ? (
            <p className="muted">{labels.empty}</p>
          ) : (
            <div className="table-scroll">
              <table className="data-table">
                <thead>
                  <tr>
                    <th>{labels.columns.symbol}</th>
                    <th>{labels.columns.change20}</th>
                    <th>{labels.columns.rsi}</th>
                    <th>{labels.columns.relativeVolume}</th>
                    <th>{labels.columns.volatility}</th>
                  </tr>
                </thead>
                <tbody>
                  {screen.rows.map((row) => (
                    <tr
                      key={`${row.symbol}-${row.exchange ?? ""}`}
                      onClick={() =>
                        onSelectSymbol(row.symbol, row.asset_class, row.exchange)
                      }
                    >
                      <td>
                        <strong>{row.symbol}</strong>
                        <span className="muted small"> {row.display_name}</span>
                      </td>
                      <td
                        className={
                          (row.metrics.change_20 ?? 0) >= 0 ? "up" : "down"
                        }
                      >
                        {asPercent(row.metrics.change_20, locale)}
                      </td>
                      <td>{asNumber(row.metrics.rsi, locale)}</td>
                      <td>{asNumber(row.metrics.relative_volume, locale, 2)}</td>
                      <td>{asPercent(row.metrics.volatility, locale, 0)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}

      {mode === "scan" && scan && (
        <>
          <p className="muted small">
            {labels.examined}: {scan.examined}
            {scan.benchmark ? ` · ${labels.benchmark}: ${scan.benchmark}` : ""}
          </p>
          {/* Restated on the board itself. A ranked list of companies reads
              as a set of picks unless it says otherwise where it is read. */}
          <p className="muted small">{scan.disclaimer}</p>

          {scan.rows.length === 0 ? (
            <p className="muted">{labels.scanEmpty}</p>
          ) : (
            <ul className="scanner-list">
              {scan.rows.map((row) => (
                <li
                  key={`${row.symbol}-${row.exchange ?? ""}`}
                  onClick={() =>
                    onSelectSymbol(row.symbol, row.asset_class, row.exchange)
                  }
                >
                  <div className="scanner-list__head">
                    <strong>{row.symbol}</strong>
                    <span className="muted small">{row.display_name}</span>
                  </div>
                  <div className="scanner-list__signals">
                    {row.signals.map((signal) => (
                      <span key={signal.kind} className="scanner-signal">
                        {labels.signals[signal.kind] ?? signal.kind}
                        {/* The measurement travels with the label: a reader
                            has to be able to judge the signal, not trust it. */}
                        <em>
                          {" "}
                          {asNumber(signal.measurement, locale, 2)} {signal.unit}
                        </em>
                      </span>
                    ))}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </>
      )}

      {unavailable.length > 0 && (
        <p className="muted small">
          {labels.unavailable}: {unavailable.join(", ")}. {labels.unavailableHint}
        </p>
      )}
    </section>
  );
};
