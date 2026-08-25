import React from "react";

import type { ContentLanguage } from "../../i18n";

import type { ModelsResponse } from "../../services/trading";

interface ModelPickerProps {
  models: ModelsResponse | null;
  selected: string;
  symbol: string;
  timeframe: string;
  /** Content language for the server, not the UI language. */
  language: ContentLanguage;
  labels: {
    label: string;
    builtIn: string;
    custom: string;
    notTrained: string;
    skill: string;
    beatsBaseline: string;
    belowBaseline: string;
    trainHint: string;
  };
  onSelect: (model: string) => void;
}

/**
 * Model selector covering both families.
 *
 * A custom model exists only for the symbol and timeframe it was fitted on,
 * so the option is shown as unavailable rather than hidden — hiding it would
 * leave the user with no idea the capability exists.
 */
export const ModelPicker: React.FC<ModelPickerProps> = ({
  models,
  selected,
  symbol,
  timeframe,
  language,
  labels,
  onSelect,
}) => {
  const customForThisChart = models?.custom.find(
    (model) =>
      model.symbol.toUpperCase() === symbol.toUpperCase() &&
      model.timeframe.toLowerCase() === timeframe.toLowerCase(),
  );
  const customKey = models?.custom_model_key ?? "aureon-net";

  return (
    <div className="model-picker">
      <label className="field field--inline">
        <span>{labels.label}</span>
        <select
          value={selected}
          onChange={(event) => onSelect(event.target.value)}
        >
          <optgroup label={labels.builtIn}>
            {(models?.built_in ?? []).map((model) => (
              <option key={model.key} value={model.key}>
                {model.display_name}
              </option>
            ))}
          </optgroup>
          <optgroup label={labels.custom}>
            <option value={customKey}>
              {customForThisChart
                ? `${labels.custom} · ${customForThisChart.model_version}`
                : `${labels.custom} (${labels.notTrained})`}
            </option>
          </optgroup>
        </select>
      </label>

      {selected === customKey && (
        <div className="model-picker__detail">
          {customForThisChart ? (
            <>
              <span
                className={
                  customForThisChart.beats_baseline ? "up small" : "down small"
                }
              >
                {labels.skill} {customForThisChart.skill_score >= 0 ? "+" : ""}
                {customForThisChart.skill_score.toFixed(3)} ·{" "}
                {customForThisChart.beats_baseline
                  ? labels.beatsBaseline
                  : labels.belowBaseline}
              </span>
              <span className="muted small">
                {(customForThisChart.directional_accuracy * 100).toFixed(1)}% ·{" "}
                {customForThisChart.candles_used}{" "}
                {language === "ja" ? "本" : "bars"}
              </span>
            </>
          ) : (
            <>
              <span className="muted small">{labels.trainHint}</span>
              <code className="train-command">
                {models?.train_command ??
                  `cargo run -p aureon-ml --bin aureon-train -- --symbol ${symbol} --timeframe ${timeframe}`}
              </code>
            </>
          )}
        </div>
      )}
    </div>
  );
};
