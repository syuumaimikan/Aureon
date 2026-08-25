import React, { useState } from "react";

import { startDemoSession, type DemoSessionResponse } from "../../services/demo";

export interface DemoSetupLabels {
  title: string;
  intro: string;
  startingBalance: string;
  targetAmount: string;
  targetDate: string;
  start: string;
  starting: string;
  signInRequired: string;
  presets: string;
  impliedReturn: string;
  impliedReturnHint: string;
  ambitious: string;
}

interface Props {
  startingEquity: number;
  baseCurrency: string;
  locale: string;
  signedIn: boolean;
  labels: DemoSetupLabels;
  onStarted: (response: DemoSessionResponse) => void;
}

/** Target multiples offered as one-tap choices. */
const PRESETS = [1.2, 1.5, 2, 3];

/** Horizons offered as one-tap choices, in days. */
const HORIZONS = [90, 180, 365, 365 * 3];

function isoDate(days: number): string {
  const date = new Date();
  date.setDate(date.getDate() + days);
  return date.toISOString().slice(0, 10);
}

/**
 * A return so large that presenting it without comment would be misleading.
 *
 * Not a block — someone may want to see what it takes to triple a book in a
 * quarter, and that is a reasonable thing to want to see. But showing the
 * number bare, in the same style as a modest one, quietly implies it is a
 * plan rather than a fantasy.
 */
const AMBITIOUS_DAILY_RETURN = 0.005;

export const DemoSetup: React.FC<Props> = ({
  startingEquity,
  baseCurrency,
  locale,
  signedIn,
  labels,
  onStarted,
}) => {
  const [target, setTarget] = useState(() => Math.round(startingEquity * 1.5));
  const [date, setDate] = useState(() => isoDate(365));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const money = (value: number) => {
    try {
      return value.toLocaleString(locale, {
        style: "currency",
        currency: baseCurrency,
        maximumFractionDigits: 0,
      });
    } catch {
      return `${value.toLocaleString(locale)} ${baseCurrency}`;
    }
  };

  // What the target actually asks for per day. Shown while they are still
  // choosing, because "double my money by March" and "0.9% a day, every day"
  // are the same statement and only one of them sounds hard.
  const days = Math.max(
    1,
    Math.round(
      (new Date(`${date}T00:00:00Z`).getTime() - Date.now()) / 86_400_000,
    ),
  );
  const dailyReturn =
    startingEquity > 0 && target > startingEquity
      ? Math.pow(target / startingEquity, 1 / days) - 1
      : null;

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onStarted(
        await startDemoSession({
          target_amount: target,
          // Midday UTC rather than midnight, so a date picked in Tokyo does
          // not land on the previous day for the server.
          target_date: new Date(`${date}T12:00:00Z`).toISOString(),
        }),
      );
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  if (!signedIn) {
    return (
      <div className="demo-setup">
        <section className="panel">
          <h2 className="panel__title">{labels.title}</h2>
          <p className="muted">{labels.signInRequired}</p>
        </section>
      </div>
    );
  }

  return (
    <div className="demo-setup">
      <section className="panel demo-setup__card">
        <h2 className="panel__title">{labels.title}</h2>
        <p className="muted small">{labels.intro}</p>

        <p className="demo-setup__balance">
          <span className="muted small">{labels.startingBalance}</span>
          <strong className="mono">{money(startingEquity)}</strong>
        </p>

        <form className="form" onSubmit={submit}>
          <label className="field">
            <span>{labels.targetAmount}</span>
            {/* `step="any"`, deliberately. With a numeric step the browser
                only accepts multiples of it offset from `min` -- and `min` is
                the starting balance, which is not a round number once fees
                have touched the book. Every preset below would then produce a
                value the form silently refuses to submit. */}
            <input
              type="number"
              min={Math.ceil(startingEquity) + 1}
              step="any"
              value={target}
              onChange={(event) => setTarget(Number(event.target.value))}
              required
            />
          </label>

          <div className="chip-row" role="group" aria-label={labels.presets}>
            {PRESETS.map((multiple) => (
              <button
                key={multiple}
                type="button"
                className={`chip ${target === Math.round(startingEquity * multiple) ? "chip--active" : ""}`}
                onClick={() => setTarget(Math.round(startingEquity * multiple))}
              >
                ×{multiple}
              </button>
            ))}
          </div>

          <label className="field">
            <span>{labels.targetDate}</span>
            <input
              type="date"
              value={date}
              min={isoDate(7)}
              onChange={(event) => setDate(event.target.value)}
              required
            />
          </label>

          <div className="chip-row">
            {HORIZONS.map((horizon) => (
              <button
                key={horizon}
                type="button"
                className={`chip ${date === isoDate(horizon) ? "chip--active" : ""}`}
                onClick={() => setDate(isoDate(horizon))}
              >
                {horizon >= 365
                  ? `${Math.round(horizon / 365)}y`
                  : `${Math.round(horizon / 30)}m`}
              </button>
            ))}
          </div>

          {dailyReturn !== null && (
            <p
              className={
                dailyReturn > AMBITIOUS_DAILY_RETURN
                  ? "feedback feedback--warn"
                  : "muted small"
              }
            >
              {labels.impliedReturn}: {(dailyReturn * 100).toFixed(3)}% ·{" "}
              {days}d
              <br />
              {dailyReturn > AMBITIOUS_DAILY_RETURN
                ? labels.ambitious
                : labels.impliedReturnHint}
            </p>
          )}

          {error && <p className="feedback feedback--error">{error}</p>}

          <button type="submit" className="button" disabled={busy}>
            {busy ? labels.starting : labels.start}
          </button>
        </form>
      </section>
    </div>
  );
};
