import React from "react";

import type { ContentLanguage } from "../../i18n";

import type { ForecastResponse } from "../../services/trading";
import {
  ReturnDistributionPanel,
  type ReturnDistributionLabels,
} from "./ReturnDistribution";
import { AttributionPanel, type AttributionLabels } from "./AttributionPanel";

interface AiInsightPanelProps {
  forecast: ForecastResponse | null;
  /** Content language for the server, not the UI language. */
  language: ContentLanguage;
  labels: {
    title: string;
    outlook: string;
    confidence: string;
    reliability: string;
    expectedMove: string;
    range: string;
    whatThisMeans: string;
    why: string;
    riskVerdict: string;
    tradeAllowed: string;
    tradeBlocked: string;
    newsEffect: string;
    model: string;
    up: string;
    flat: string;
    down: string;
    loading: string;
  };
  distributionLabels: ReturnDistributionLabels;
  attributionLabels: AttributionLabels;
}

/**
 * The beginner-facing read of a forecast.
 *
 * Everything here traces back to a computed value: the probability bar is the
 * model's own distribution, the range is its 95% interval, and the driver list
 * comes from the backend narrative. Nothing is generated for flavour.
 */
export const AiInsightPanel: React.FC<AiInsightPanelProps> = ({
  forecast,
  language,
  labels,
  distributionLabels,
  attributionLabels,
}) => {
  if (!forecast) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted">{labels.loading}</p>
      </section>
    );
  }

  const { forecast: chart, decision, news_adjustment: news } = forecast;
  const narrative = chart.narrative;
  const summary =
    language === "ja" ? narrative.summary_ja : narrative.summary_en;
  const drivers =
    language === "ja" ? narrative.drivers_ja : narrative.drivers_en;

  const probabilities = chart.probabilities;
  const finalPoint = chart.points[chart.points.length - 1];
  const lowPct = finalPoint
    ? ((finalPoint.lower_95 - chart.anchor_price) / chart.anchor_price) * 100
    : 0;
  const highPct = finalPoint
    ? ((finalPoint.upper_95 - chart.anchor_price) / chart.anchor_price) * 100
    : 0;

  const direction =
    chart.expected_return > 0.004
      ? "up"
      : chart.expected_return < -0.004
        ? "down"
        : "flat";

  return (
    <section className="panel ai-insight">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        <span className={`signal-pill signal-pill--${direction}`}>
          {direction === "up"
            ? labels.up
            : direction === "down"
              ? labels.down
              : labels.flat}
        </span>
      </header>

      {/* One horizontal bar reads faster than three numbers for a beginner. */}
      <div className="probability-bar" role="img" aria-label={labels.outlook}>
        <span
          className="probability-bar__segment probability-bar__segment--up"
          style={{ width: `${probabilities.bullish * 100}%` }}
        />
        <span
          className="probability-bar__segment probability-bar__segment--flat"
          style={{ width: `${probabilities.neutral * 100}%` }}
        />
        <span
          className="probability-bar__segment probability-bar__segment--down"
          style={{ width: `${probabilities.bearish * 100}%` }}
        />
      </div>
      <div className="probability-legend">
        <span className="up">
          {labels.up} {(probabilities.bullish * 100).toFixed(0)}%
        </span>
        <span className="muted">
          {labels.flat} {(probabilities.neutral * 100).toFixed(0)}%
        </span>
        <span className="down">
          {labels.down} {(probabilities.bearish * 100).toFixed(0)}%
        </span>
      </div>

      <dl className="stat-list">
        <div>
          <dt>{labels.expectedMove}</dt>
          <dd className={chart.expected_return >= 0 ? "up" : "down"}>
            {chart.expected_return >= 0 ? "+" : ""}
            {(chart.expected_return * 100).toFixed(2)}%
          </dd>
        </div>
        <div>
          <dt>{labels.range}</dt>
          <dd>
            {lowPct >= 0 ? "+" : ""}
            {lowPct.toFixed(2)}% … {highPct >= 0 ? "+" : ""}
            {highPct.toFixed(2)}%
          </dd>
        </div>
        <div>
          <dt>{labels.confidence}</dt>
          <dd>{(chart.confidence * 100).toFixed(0)}%</dd>
        </div>
        <div>
          <dt>{labels.reliability}</dt>
          <dd className="stars" aria-label={`${narrative.reliability_stars}/3`}>
            {"★".repeat(narrative.reliability_stars)}
            {"☆".repeat(3 - narrative.reliability_stars)}
          </dd>
        </div>
        <div>
          <dt>{labels.model}</dt>
          <dd className="mono small">{forecast.model}</dd>
        </div>
      </dl>

      <h4>{labels.whatThisMeans}</h4>
      <p className="summary">{summary}</p>

      <h4>{labels.why}</h4>
      <ul className="driver-list">
        {drivers.map((driver) => (
          <li key={driver}>{driver}</li>
        ))}
      </ul>

      <div
        className={`verdict verdict--${decision.risk.allow_trade ? "ok" : "blocked"}`}
      >
        <strong>{labels.riskVerdict}</strong>
        <span>
          {decision.risk.allow_trade
            ? labels.tradeAllowed
            : labels.tradeBlocked}
        </span>
        <p className="muted small">{decision.risk.reason}</p>
      </div>

      {news.applied && (
        <p className="muted small">
          <strong>{labels.newsEffect}:</strong> {news.rationale}
        </p>
      )}

      {forecast.model_note && (
        <p className="feedback feedback--warn small">{forecast.model_note}</p>
      )}

      {/* The shape behind the headline number, and the arithmetic behind the
          shape. Both come from the same response; neither is generated. */}
      {forecast.distribution && (
        <ReturnDistributionPanel
          distribution={forecast.distribution}
          labels={distributionLabels}
        />
      )}

      {forecast.attribution && (
        <AttributionPanel
          attribution={forecast.attribution}
          labels={attributionLabels}
        />
      )}
    </section>
  );
};
