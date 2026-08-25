import React, { useEffect, useState } from "react";

import {
  StrategyEvaluation,
  evaluateDraft,
  saveStrategy,
  validateStrategy,
} from "../../services/account";
import {
  Action,
  Rule,
  Sizing,
  Strategy,
  blankSizing,
  blankStrategy,
} from "../../services/strategy";
import { ConditionEditor } from "./ConditionEditor";

const TIMEFRAMES = ["m5", "m15", "h1", "h4", "d1", "w1"];
const SIZINGS: Sizing["type"][] = [
  "risk_fraction",
  "fraction_of_cash",
  "fraction_of_equity",
  "notional",
  "quantity",
  "entire_position",
];
const ACTIONS: Action["type"][] = ["buy", "sell", "close_position", "hold"];

interface BotBuilderProps {
  signedIn: boolean;
  /** Pre-fills the first instrument from whatever the chart is showing. */
  initialSymbol?: { symbol: string; asset_class: string; exchange?: string | null };
  /** An existing bot to edit; a new one is started when absent. */
  editing?: Strategy | null;
  labels: Record<string, string>;
  conditionLabels: Record<string, string>;
  onSaved?: () => void;
  onClose?: () => void;
}

/**
 * Builds a rule-based bot.
 *
 * The document being edited is the one the engine runs and a plugin file
 * carries — there is no compilation step that could disagree with what is on
 * screen. Validation is the server's, not a copy of its rules re-implemented
 * here, so the editor cannot drift out of step with what will actually be
 * accepted.
 *
 * Saving is deliberately not the same as running: a new bot is stored disabled,
 * and the dry run is what tells you whether it does what you meant.
 */
export const BotBuilder: React.FC<BotBuilderProps> = ({
  signedIn,
  initialSymbol,
  editing,
  labels,
  conditionLabels,
  onSaved,
  onClose,
}) => {
  const [strategy, setStrategy] = useState<Strategy>(
    () => editing ?? blankStrategy(initialSymbol),
  );
  const [issues, setIssues] = useState<Array<{ field: string; message: string }>>(
    [],
  );
  const [requiredHistory, setRequiredHistory] = useState(0);
  const [evaluation, setEvaluation] = useState<StrategyEvaluation | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    if (editing) setStrategy(editing);
  }, [editing]);

  // Validate against the server as the document changes, debounced so typing a
  // name does not produce a request per keystroke.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      validateStrategy(strategy)
        .then((result) => {
          setIssues(result.issues);
          setRequiredHistory(result.required_history);
        })
        .catch(() => setIssues([]));
    }, 350);
    return () => window.clearTimeout(timer);
  }, [strategy]);

  const patch = (changes: Partial<Strategy>) =>
    setStrategy((current) => ({ ...current, ...changes }));

  const patchRule = (index: number, changes: Partial<Rule>) =>
    setStrategy((current) => ({
      ...current,
      rules: current.rules.map((rule, position) =>
        position === index ? { ...rule, ...changes } : rule,
      ),
    }));

  const moveRule = (index: number, delta: number) =>
    setStrategy((current) => {
      const target = index + delta;
      if (target < 0 || target >= current.rules.length) return current;
      const rules = [...current.rules];
      [rules[index], rules[target]] = [rules[target], rules[index]];
      return { ...current, rules };
    });

  const dryRun = async () => {
    setBusy(true);
    setMessage(null);
    setEvaluation(null);
    try {
      setEvaluation(await evaluateDraft(strategy));
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const save = async () => {
    setBusy(true);
    setMessage(null);
    try {
      await saveStrategy(strategy);
      setMessage(labels.saved);
      onSaved?.();
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const sizingOf = (action: Action): Sizing | null =>
    action.type === "buy" || action.type === "sell" ? action.sizing : null;

  return (
    <section className="panel bot-builder">
      <header className="panel__header">
        <h3>{editing ? labels.editTitle : labels.title}</h3>
        {onClose && (
          <button type="button" className="chip chip--small" onClick={onClose}>
            {labels.close}
          </button>
        )}
      </header>
      <p className="muted small">{labels.hint}</p>

      {/* ------------------------------------------------------ identity */}
      <div className="builder-grid">
        <label>
          {labels.id}
          <input
            type="text"
            value={strategy.id}
            placeholder="my-first-bot"
            onChange={(event) => patch({ id: event.target.value })}
          />
        </label>
        <label>
          {labels.name}
          <input
            type="text"
            value={strategy.name}
            onChange={(event) => patch({ name: event.target.value })}
          />
        </label>
        <label>
          {labels.timeframe}
          <select
            value={strategy.timeframe}
            onChange={(event) => patch({ timeframe: event.target.value })}
          >
            {TIMEFRAMES.map((frame) => (
              <option key={frame} value={frame}>
                {frame.toUpperCase()}
              </option>
            ))}
          </select>
        </label>
      </div>

      <label className="builder-full">
        {labels.description}
        <input
          type="text"
          value={strategy.description}
          onChange={(event) => patch({ description: event.target.value })}
        />
      </label>

      {/* --------------------------------------------------- instruments */}
      <h4>{labels.instruments}</h4>
      {strategy.instruments.map((instrument, index) => (
        <div key={index} className="builder-grid">
          <input
            type="text"
            value={instrument.symbol}
            placeholder="AAPL"
            onChange={(event) =>
              patch({
                instruments: strategy.instruments.map((item, position) =>
                  position === index
                    ? { ...item, symbol: event.target.value.toUpperCase() }
                    : item,
                ),
              })
            }
          />
          <select
            value={instrument.asset_class}
            onChange={(event) =>
              patch({
                instruments: strategy.instruments.map((item, position) =>
                  position === index
                    ? { ...item, asset_class: event.target.value }
                    : item,
                ),
              })
            }
          >
            <option value="stock">{labels.stock}</option>
            <option value="crypto">{labels.crypto}</option>
          </select>
          <button
            type="button"
            className="chip chip--small"
            onClick={() =>
              patch({
                instruments: strategy.instruments.filter(
                  (_, position) => position !== index,
                ),
              })
            }
          >
            {labels.remove}
          </button>
        </div>
      ))}
      <button
        type="button"
        className="chip chip--small"
        onClick={() =>
          patch({
            instruments: [
              ...strategy.instruments,
              { symbol: "", asset_class: "stock", exchange: null },
            ],
          })
        }
      >
        + {labels.instrument}
      </button>

      {/* --------------------------------------------------------- rules */}
      <h4>{labels.rules}</h4>
      <p className="muted small">{labels.rulesHint}</p>

      {strategy.rules.map((rule, index) => (
        <div key={index} className="rule-card">
          <div className="rule-card__head">
            <input
              type="text"
              value={rule.name}
              onChange={(event) => patchRule(index, { name: event.target.value })}
            />
            <label className="muted small">
              <input
                type="checkbox"
                checked={rule.enabled}
                onChange={(event) =>
                  patchRule(index, { enabled: event.target.checked })
                }
              />
              {labels.enabled}
            </label>
            <button
              type="button"
              className="chip chip--small"
              onClick={() => moveRule(index, -1)}
              disabled={index === 0}
              aria-label={labels.moveUp}
            >
              ↑
            </button>
            <button
              type="button"
              className="chip chip--small"
              onClick={() => moveRule(index, 1)}
              disabled={index === strategy.rules.length - 1}
              aria-label={labels.moveDown}
            >
              ↓
            </button>
            <button
              type="button"
              className="chip chip--small"
              onClick={() =>
                patch({
                  rules: strategy.rules.filter((_, position) => position !== index),
                })
              }
            >
              {labels.remove}
            </button>
          </div>

          <span className="muted small">{labels.when}</span>
          <ConditionEditor
            value={rule.when}
            onChange={(when) => patchRule(index, { when })}
            labels={conditionLabels}
          />

          <span className="muted small">{labels.then}</span>
          <div className="builder-grid">
            <select
              value={rule.action.type}
              onChange={(event) => {
                const type = event.target.value as Action["type"];
                patchRule(index, {
                  action:
                    type === "buy" || type === "sell"
                      ? { type, sizing: blankSizing("risk_fraction") }
                      : ({ type } as Action),
                });
              }}
            >
              {ACTIONS.map((type) => (
                <option key={type} value={type}>
                  {labels[type] ?? type}
                </option>
              ))}
            </select>

            {sizingOf(rule.action) && (
              <>
                <select
                  value={sizingOf(rule.action)!.type}
                  onChange={(event) =>
                    patchRule(index, {
                      action: {
                        ...rule.action,
                        sizing: blankSizing(event.target.value as Sizing["type"]),
                      } as Action,
                    })
                  }
                >
                  {SIZINGS.map((type) => (
                    <option key={type} value={type}>
                      {labels[type] ?? type}
                    </option>
                  ))}
                </select>

                {Object.entries(sizingOf(rule.action)!)
                  .filter(([key]) => key !== "type")
                  .map(([key, current]) => (
                    <label key={key} className="muted small">
                      {labels[key] ?? key}
                      <input
                        type="number"
                        step={0.001}
                        value={current as number}
                        onChange={(event) =>
                          patchRule(index, {
                            action: {
                              ...rule.action,
                              sizing: {
                                ...sizingOf(rule.action)!,
                                [key]: Number(event.target.value) || 0,
                              },
                            } as Action,
                          })
                        }
                      />
                    </label>
                  ))}
              </>
            )}
          </div>
        </div>
      ))}

      <button
        type="button"
        className="chip chip--small"
        onClick={() =>
          patch({
            rules: [
              ...strategy.rules,
              {
                name: `${labels.rule} ${strategy.rules.length + 1}`,
                description: "",
                when: { type: "always" },
                action: { type: "hold" },
                enabled: true,
              },
            ],
          })
        }
      >
        + {labels.rule}
      </button>

      {/* -------------------------------------------------------- guards */}
      <h4>{labels.guards}</h4>
      <p className="muted small">{labels.guardsHint}</p>
      <div className="builder-grid">
        <label>
          {labels.maxPosition}
          <input
            type="number"
            step={0.01}
            min={0.01}
            max={1}
            value={strategy.guards.max_position_fraction}
            onChange={(event) =>
              patch({
                guards: {
                  ...strategy.guards,
                  max_position_fraction: Number(event.target.value) || 0,
                },
              })
            }
          />
        </label>
        <label>
          {labels.stopLoss}
          <input
            type="number"
            step={0.01}
            value={strategy.guards.stop_loss_pct ?? ""}
            placeholder={labels.none}
            onChange={(event) =>
              patch({
                guards: {
                  ...strategy.guards,
                  stop_loss_pct:
                    event.target.value === "" ? null : Number(event.target.value),
                },
              })
            }
          />
        </label>
        <label>
          {labels.maxDailyLoss}
          <input
            type="number"
            step={0.01}
            value={strategy.guards.max_daily_loss_fraction ?? ""}
            placeholder={labels.none}
            onChange={(event) =>
              patch({
                guards: {
                  ...strategy.guards,
                  max_daily_loss_fraction:
                    event.target.value === "" ? null : Number(event.target.value),
                },
              })
            }
          />
        </label>
      </div>

      <div className="checkbox-row">
        <label className="muted small">
          <input
            type="checkbox"
            checked={strategy.guards.respect_risk_engine}
            onChange={(event) =>
              patch({
                guards: {
                  ...strategy.guards,
                  respect_risk_engine: event.target.checked,
                },
              })
            }
          />
          {labels.riskGate}
        </label>
        <label className="muted small">
          <input
            type="checkbox"
            checked={strategy.guards.only_when_market_open}
            onChange={(event) =>
              patch({
                guards: {
                  ...strategy.guards,
                  only_when_market_open: event.target.checked,
                },
              })
            }
          />
          {labels.marketHours}
        </label>
      </div>

      {!strategy.guards.respect_risk_engine && (
        <p className="down small">{labels.riskGateOffWarning}</p>
      )}

      {/* ------------------------------------------------------- verdict */}
      {issues.length > 0 && (
        <div className="verdict verdict--blocked">
          <strong>{labels.problems}</strong>
          <ul className="driver-list">
            {issues.map((issue) => (
              <li key={`${issue.field}-${issue.message}`}>
                {issue.field}: {issue.message}
              </li>
            ))}
          </ul>
        </div>
      )}

      {issues.length === 0 && requiredHistory > 0 && (
        <p className="muted small">
          {labels.requiredHistory}: {requiredHistory}
        </p>
      )}

      <div className="bot-card__meta">
        <button
          type="button"
          className="chip"
          onClick={dryRun}
          disabled={busy || issues.length > 0}
        >
          {busy ? labels.running : labels.dryRun}
        </button>
        <button
          type="button"
          className="chip chip--active"
          onClick={save}
          disabled={busy || issues.length > 0 || !signedIn}
        >
          {labels.save}
        </button>
      </div>

      {!signedIn && <p className="muted small">{labels.signInToSave}</p>}

      {evaluation && (
        <div
          className={`verdict verdict--${evaluation.decision.order ? "ok" : "blocked"}`}
        >
          <strong>
            {evaluation.symbol} · {evaluation.price.toFixed(2)}
          </strong>
          <p>
            {evaluation.decision.order
              ? `${labels.wouldTrade}: ${evaluation.decision.order.side.toUpperCase()} ${evaluation.decision.order.quantity.toFixed(4)}`
              : labels.wouldNotTrade}
          </p>
          <ul className="driver-list">
            {evaluation.decision.explanation.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
      )}

      {message && <p className="muted small">{message}</p>}
    </section>
  );
};
