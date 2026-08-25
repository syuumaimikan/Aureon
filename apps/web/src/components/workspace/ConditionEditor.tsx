import React from "react";

import {
  Condition,
  Indicator,
  PERIOD_INDICATORS,
  SignalDirection,
  blankCondition,
} from "../../services/strategy";

const CONDITION_TYPES: Condition["type"][] = [
  "always",
  "is_above",
  "is_below",
  "crosses",
  "ai_signal_is",
  "ai_confidence_at_least",
  "ai_expected_return_at_least",
  "ai_expected_return_at_most",
  "risk_allows_trade",
  "news_sentiment_at_least",
  "news_sentiment_at_most",
  "regime_is",
  "has_position",
  "no_position",
  "position_gain_at_least",
  "position_loss_at_least",
  "market_open",
  "all",
  "any",
  "not",
];

const SIGNALS: SignalDirection[] = [
  "strong_buy",
  "buy",
  "hold",
  "sell",
  "strong_sell",
];

const REGIMES = ["trending", "ranging", "volatile", "calm", "crisis"];

/** One indicator: a kind, plus whatever that kind needs. */
const IndicatorEditor: React.FC<{
  value: Indicator;
  onChange: (next: Indicator) => void;
  labels: Record<string, string>;
}> = ({ value, onChange, labels }) => {
  const kind = value.type === "scaled" ? "scaled" : value.type;

  const switchKind = (next: string) => {
    if (next === "close") onChange({ type: "close" });
    else if (next === "constant") onChange({ type: "constant", value: 100 });
    else if (next === "scaled")
      onChange({ type: "scaled", of: { type: "sma", period: 20 }, factor: 1.02 });
    else
      onChange({
        type: next as "sma",
        period: 20,
      });
  };

  return (
    <span className="indicator-editor">
      <select value={kind} onChange={(event) => switchKind(event.target.value)}>
        <option value="close">{labels.close ?? "close"}</option>
        {PERIOD_INDICATORS.map((type) => (
          <option key={type} value={type}>
            {labels[type] ?? type}
          </option>
        ))}
        <option value="constant">{labels.constant ?? "constant"}</option>
        <option value="scaled">{labels.scaled ?? "scaled"}</option>
      </select>

      {"period" in value && (
        <input
          type="number"
          min={1}
          value={value.period}
          onChange={(event) =>
            onChange({ ...value, period: Number(event.target.value) || 1 })
          }
        />
      )}

      {value.type === "constant" && (
        <input
          type="number"
          value={value.value}
          onChange={(event) =>
            onChange({ type: "constant", value: Number(event.target.value) || 0 })
          }
        />
      )}

      {value.type === "scaled" && (
        <>
          <IndicatorEditor
            value={value.of}
            onChange={(of) => onChange({ ...value, of })}
            labels={labels}
          />
          <span className="muted small">×</span>
          <input
            type="number"
            step={0.01}
            value={value.factor}
            onChange={(event) =>
              onChange({ ...value, factor: Number(event.target.value) || 1 })
            }
          />
        </>
      )}
    </span>
  );
};

interface ConditionEditorProps {
  value: Condition;
  onChange: (next: Condition) => void;
  labels: Record<string, string>;
  /** Nesting depth, used to stop `all`/`any` from growing without limit. */
  depth?: number;
}

/**
 * Edits one condition, recursing through `all`, `any` and `not`.
 *
 * The type dropdown swaps in a fresh value of the chosen kind rather than
 * trying to carry fields across, because a half-converted condition would
 * serialize to something the engine reads differently from what is displayed.
 */
export const ConditionEditor: React.FC<ConditionEditorProps> = ({
  value,
  onChange,
  labels,
  depth = 0,
}) => {
  const numberField = (
    field: string,
    current: number,
    step = 0.01,
  ): React.ReactNode => (
    <input
      type="number"
      step={step}
      value={current}
      onChange={(event) =>
        onChange({ ...value, [field]: Number(event.target.value) || 0 } as Condition)
      }
    />
  );

  return (
    <div className={`condition-editor condition-editor--${depth % 2}`}>
      <select
        value={value.type}
        onChange={(event) =>
          onChange(blankCondition(event.target.value as Condition["type"]))
        }
      >
        {CONDITION_TYPES.map((type) => (
          <option key={type} value={type}>
            {labels[type] ?? type}
          </option>
        ))}
      </select>

      {(value.type === "is_above" || value.type === "is_below") && (
        <>
          <IndicatorEditor
            value={value.left}
            onChange={(left) => onChange({ ...value, left })}
            labels={labels}
          />
          <IndicatorEditor
            value={value.right}
            onChange={(right) => onChange({ ...value, right })}
            labels={labels}
          />
        </>
      )}

      {value.type === "crosses" && (
        <>
          <IndicatorEditor
            value={value.left}
            onChange={(left) => onChange({ ...value, left })}
            labels={labels}
          />
          <select
            value={value.direction}
            onChange={(event) =>
              onChange({
                ...value,
                direction: event.target.value as "above" | "below",
              })
            }
          >
            <option value="above">{labels.above ?? "above"}</option>
            <option value="below">{labels.below ?? "below"}</option>
          </select>
          <IndicatorEditor
            value={value.right}
            onChange={(right) => onChange({ ...value, right })}
            labels={labels}
          />
        </>
      )}

      {value.type === "ai_signal_is" && (
        <span className="checkbox-row">
          {SIGNALS.map((signal) => (
            <label key={signal} className="muted small">
              <input
                type="checkbox"
                checked={value.signals.includes(signal)}
                onChange={(event) =>
                  onChange({
                    ...value,
                    signals: event.target.checked
                      ? [...value.signals, signal]
                      : value.signals.filter((item) => item !== signal),
                  })
                }
              />
              {labels[signal] ?? signal}
            </label>
          ))}
        </span>
      )}

      {value.type === "regime_is" && (
        <span className="checkbox-row">
          {REGIMES.map((regime) => (
            <label key={regime} className="muted small">
              <input
                type="checkbox"
                checked={value.regimes.includes(regime)}
                onChange={(event) =>
                  onChange({
                    ...value,
                    regimes: event.target.checked
                      ? [...value.regimes, regime]
                      : value.regimes.filter((item) => item !== regime),
                  })
                }
              />
              {labels[regime] ?? regime}
            </label>
          ))}
        </span>
      )}

      {"threshold" in value && numberField("threshold", value.threshold)}
      {"fraction" in value && numberField("fraction", value.fraction)}

      {(value.type === "all" || value.type === "any") && (
        <div className="condition-children">
          {value.conditions.map((child, index) => (
            // Index keys are correct here: these are positional slots in an
            // ordered list with no stable identity of their own.
            <div key={index} className="condition-child">
              <ConditionEditor
                value={child}
                onChange={(next) =>
                  onChange({
                    ...value,
                    conditions: value.conditions.map((item, position) =>
                      position === index ? next : item,
                    ),
                  })
                }
                labels={labels}
                depth={depth + 1}
              />
              <button
                type="button"
                className="chip chip--small"
                onClick={() =>
                  onChange({
                    ...value,
                    conditions: value.conditions.filter(
                      (_, position) => position !== index,
                    ),
                  })
                }
                aria-label={labels.removeCondition ?? "remove"}
              >
                ×
              </button>
            </div>
          ))}
          {depth < 3 && (
            <button
              type="button"
              className="chip chip--small"
              onClick={() =>
                onChange({
                  ...value,
                  conditions: [...value.conditions, { type: "always" }],
                })
              }
            >
              + {labels.addCondition ?? "condition"}
            </button>
          )}
        </div>
      )}

      {value.type === "not" && (
        <div className="condition-children">
          <ConditionEditor
            value={value.condition}
            onChange={(condition) => onChange({ ...value, condition })}
            labels={labels}
            depth={depth + 1}
          />
        </div>
      )}
    </div>
  );
};
