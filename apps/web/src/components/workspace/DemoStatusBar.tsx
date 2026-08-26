import React, { useState } from "react";

import {
  AUREON_AI_ID,
  endDemoSession,
  setDemoMode,
  type AiSymbol,
  type DemoMode,
  type ExecutionMode,
  type DemoProgress,
  type DemoSession,
  type DemoSessionResponse,
} from "../../services/demo";

export interface DemoStatusLabels {
  target: string;
  equity: string;
  daysLeft: string;
  onTrack: string;
  behind: string;
  met: string;
  expired: string;
  needsDaily: string;
  manual: string;
  auto: string;
  autoHint: string;
  manualHint: string;
  endRun: string;
  confirmEnd: string;
  switching: string;
  aiTrades: string;
  aiTradesHint: string;
  fills: string;
  instant: string;
  realistic: string;
  instantHint: string;
  realisticHint: string;
}

interface Props {
  session: DemoSession;
  progress: DemoProgress;
  baseCurrency: string;
  locale: string;
  labels: DemoStatusLabels;
  /**
   * What the AI trades if auto mode is turned on with nothing chosen yet.
   *
   * The instrument on screen, because that is the one the user is looking at
   * when they reach for the switch — and picking it for them beats refusing
   * with a setup step they did not know existed.
   */
  currentInstrument: AiSymbol;
  onChanged: (response: DemoSessionResponse) => void;
}

/**
 * The run's state, always on screen while the demo scene is open.
 *
 * The mode switch lives here rather than in a settings panel because the
 * moment a user wants it is the moment they have decided the bot is wrong —
 * and at that moment it needs to be one click away, not three.
 */
export const DemoStatusBar: React.FC<Props> = ({
  session,
  progress,
  baseCurrency,
  locale,
  labels,
  currentInstrument,
  onChanged,
}) => {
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
      return `${Math.round(value).toLocaleString(locale)} ${baseCurrency}`;
    }
  };

  const switchTo = async (mode: DemoMode) => {
    if (mode === session.mode) return;
    setBusy(true);
    setError(null);
    try {
      // Turning auto on with nothing set up enrols the built-in AI on the
      // instrument in view, rather than refusing with a step the user did
      // not know was required.
      const bots =
        mode === "auto" && session.bot_ids.length === 0
          ? [AUREON_AI_ID]
          : session.bot_ids;
      const symbols =
        bots.includes(AUREON_AI_ID) && session.ai_symbols.length === 0
          ? [currentInstrument]
          : session.ai_symbols;

      onChanged(await setDemoMode(mode, bots, symbols));
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  const setExecution = async (execution: ExecutionMode) => {
    if (execution === session.execution) return;
    setBusy(true);
    setError(null);
    try {
      // The trading mode is sent unchanged: this endpoint sets everything at
      // once, and omitting it would silently switch manual to auto.
      onChanged(
        await setDemoMode(session.mode, session.bot_ids, session.ai_symbols, execution),
      );
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  const end = async () => {
    if (!window.confirm(labels.confirmEnd)) return;
    setBusy(true);
    setError(null);
    try {
      onChanged(await endDemoSession());
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  // Which of the four things is true about this run. Only one is shown, so
  // there is never a "behind schedule" badge next to a "target met" one.
  const status = progress.met
    ? { text: labels.met, tone: "up" }
    : progress.expired
      ? { text: labels.expired, tone: "down" }
      : progress.on_track
        ? { text: labels.onTrack, tone: "up" }
        : { text: labels.behind, tone: "down" };

  return (
    <div className="demo-status">
      <div className="demo-status__figures">
        <span>
          <span className="muted small">{labels.equity}</span>{" "}
          <strong className="mono">{money(progress.current_equity)}</strong>
        </span>
        <span>
          <span className="muted small">{labels.target}</span>{" "}
          <strong className="mono">{money(progress.target_amount)}</strong>
        </span>
        <span>
          <span className="muted small">{labels.daysLeft}</span>{" "}
          <strong className="mono">{progress.days_remaining}</strong>
        </span>
        <span className={status.tone}>{status.text}</span>
        {progress.required_daily_return !== null && (
          <span className="muted small">
            {labels.needsDaily}{" "}
            {(progress.required_daily_return * 100).toFixed(3)}%
          </span>
        )}
      </div>

      <div
        className="demo-status__bar"
        role="progressbar"
        aria-valuenow={Math.round(progress.progress * 100)}
        aria-valuemin={0}
        aria-valuemax={100}
      >
        <span style={{ width: `${progress.progress * 100}%` }} />
      </div>

      {session.mode === "auto" && session.bot_ids.includes(AUREON_AI_ID) && (
        <p className="muted small">
          {labels.aiTrades}:{" "}
          {session.ai_symbols.map((entry) => entry.symbol).join(", ")} ·{" "}
          {labels.aiTradesHint}
        </p>
      )}

      <div className="demo-status__controls">
        <div className="book-switch" role="group">
          {(["manual", "auto"] as DemoMode[]).map((mode) => (
            <button
              key={mode}
              type="button"
              className={`book-switch__item ${session.mode === mode ? "is-active" : ""}`}
              aria-pressed={session.mode === mode}
              disabled={busy}
              onClick={() => void switchTo(mode)}
              title={mode === "auto" ? labels.autoHint : labels.manualHint}
            >
              {busy
                ? labels.switching
                : mode === "auto"
                  ? labels.auto
                  : labels.manual}
            </button>
          ))}
        </div>

        {/* Sits beside the manual/auto switch because it is the same kind
            of choice: how the run behaves, changeable at any time. */}
        <div className="book-switch" role="group" aria-label={labels.fills}>
          {(["instant", "realistic"] as ExecutionMode[]).map((option) => (
            <button
              key={option}
              type="button"
              className={`book-switch__item ${session.execution === option ? "is-active" : ""}`}
              aria-pressed={session.execution === option}
              disabled={busy}
              title={option === "instant" ? labels.instantHint : labels.realisticHint}
              onClick={() => void setExecution(option)}
            >
              {option === "instant" ? labels.instant : labels.realistic}
            </button>
          ))}
        </div>

        <button
          type="button"
          className="chip"
          disabled={busy}
          onClick={() => void end()}
        >
          {labels.endRun}
        </button>
      </div>

      {error && <p className="feedback feedback--error small">{error}</p>}
    </div>
  );
};
