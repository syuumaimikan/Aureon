import React, { useEffect, useState } from "react";

import {
  StrategyEvaluation,
  StrategySummary,
  deleteStrategy,
  evaluateStrategy,
  listStrategies,
} from "../../services/account";
import type { Strategy } from "../../services/strategy";

interface BotPanelProps {
  /** Saved bots belong to an account; without one only presets are listed. */
  signedIn: boolean;
  /** Changes when a plugin is installed or removed, to force a reload. */
  reloadKey?: number;
  labels: {
    title: string;
    presets: string;
    saved: string;
    noSaved: string;
    dryRun: string;
    running: string;
    dryRunHint: string;
    wouldTrade: string;
    wouldNotTrade: string;
    blocked: string;
    rules: string;
    guards: string;
    stopLoss: string;
    maxPosition: string;
    riskGate: string;
    on: string;
    off: string;
    disabled: string;
    signInForSaved: string;
    fromPlugin: string;
    create: string;
    edit: string;
    delete: string;
  };
  /** Opens the builder — with a bot to edit, or blank for a new one. */
  onEdit?: (strategy: Strategy | null) => void;
}

/**
 * The trading bots.
 *
 * Every action here is a dry run. Evaluating tells you what a bot *would* do
 * against live data without touching the account, which is the only safe way
 * to inspect one — especially one you did not write.
 */
export const BotPanel: React.FC<BotPanelProps> = ({
  signedIn,
  reloadKey,
  labels,
  onEdit,
}) => {
  const [saved, setSaved] = useState<StrategySummary[]>([]);
  const [presets, setPresets] = useState<StrategySummary[]>([]);
  const [evaluation, setEvaluation] = useState<StrategyEvaluation | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    listStrategies()
      .then((response) => {
        setSaved(response.saved);
        setPresets(response.presets);
      })
      .catch(() => {
        setSaved([]);
        setPresets([]);
      });
  }, [signedIn, reloadKey, revision]);

  const run = async (strategy: StrategySummary) => {
    setBusyId(strategy.id);
    setEvaluation(null);
    try {
      setEvaluation(await evaluateStrategy(strategy.id));
    } catch {
      setEvaluation(null);
    } finally {
      setBusyId(null);
    }
  };

  const card = (strategy: StrategySummary, owned = false) => (
    <div key={strategy.id} className="bot-card">
      <div className="bot-card__head">
        <strong>{strategy.name}</strong>
        {strategy.id.includes("::") && (
          <span className="tag tag--catalog">
            {labels.fromPlugin} {strategy.id.split("::")[0]}
          </span>
        )}
        {!strategy.enabled && (
          <span className="tag tag--catalog">{labels.disabled}</span>
        )}
      </div>
      <p className="muted small">{strategy.description}</p>

      <div className="bot-card__meta">
        <span className="muted small">
          {strategy.instruments.map((item) => item.symbol).join(", ")} ·{" "}
          {strategy.timeframe.toUpperCase()}
        </span>
        <span className="muted small">
          {labels.rules}: {strategy.rules.filter((rule) => rule.enabled).length}
        </span>
      </div>

      <div className="bot-card__guards">
        <span className="muted small">
          {labels.maxPosition}{" "}
          {(strategy.guards.max_position_fraction * 100).toFixed(0)}%
        </span>
        {strategy.guards.stop_loss_pct != null && (
          <span className="muted small">
            {labels.stopLoss} {(strategy.guards.stop_loss_pct * 100).toFixed(0)}%
          </span>
        )}
        <span
          className={strategy.guards.respect_risk_engine ? "up small" : "down small"}
        >
          {labels.riskGate}{" "}
          {strategy.guards.respect_risk_engine ? labels.on : labels.off}
        </span>
      </div>

      <div className="bot-card__meta">
        <button
          type="button"
          className="chip"
          onClick={() => run(strategy)}
          disabled={busyId !== null}
        >
          {busyId === strategy.id ? labels.running : labels.dryRun}
        </button>
        {onEdit && signedIn && (
          <button
            type="button"
            className="chip"
            onClick={() => onEdit(strategy)}
          >
            {labels.edit}
          </button>
        )}
        {owned && (
          <button
            type="button"
            className="chip"
            onClick={async () => {
              await deleteStrategy(strategy.id);
              setRevision((value) => value + 1);
            }}
          >
            {labels.delete}
          </button>
        )}
      </div>
    </div>
  );

  return (
    <section className="panel bot-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        {onEdit && (
          <button
            type="button"
            className="chip chip--active"
            onClick={() => onEdit(null)}
          >
            + {labels.create}
          </button>
        )}
      </header>
      <p className="muted small">{labels.dryRunHint}</p>

      <h4>{labels.saved}</h4>
      {saved.length === 0 ? (
        <p className="muted small">
          {signedIn ? labels.noSaved : labels.signInForSaved}
        </p>
      ) : (
        saved.map((strategy) => card(strategy, true))
      )}

      <h4>{labels.presets}</h4>
      {presets.map((strategy) => card(strategy))}

      {evaluation && (
        <div
          className={`verdict verdict--${
            evaluation.decision.order ? "ok" : "blocked"
          }`}
        >
          <strong>
            {evaluation.strategy_name} · {evaluation.symbol}
          </strong>
          <p>
            {evaluation.decision.order
              ? `${labels.wouldTrade}: ${evaluation.decision.order.side.toUpperCase()} ${evaluation.decision.order.quantity.toFixed(4)}`
              : labels.wouldNotTrade}
          </p>
          {evaluation.decision.blocked_by != null && (
            <p className="muted small">
              {labels.blocked}: {JSON.stringify(evaluation.decision.blocked_by)}
            </p>
          )}
          <ul className="driver-list">
            {evaluation.decision.explanation.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
};
