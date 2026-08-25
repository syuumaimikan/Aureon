import React from "react";

import type { Attribution } from "../../services/trading";

export interface AttributionLabels {
  title: string;
  intro: string;
  ensembleBase: string;
  finalForecast: string;
  disagreement: string;
  disagreementHigh: string;
  unexplained: string;
  unexplainedNote: string;
}

interface Props {
  attribution: Attribution;
  labels: AttributionLabels;
}

/** Above this, the members are arguing enough to be worth saying so. */
const HIGH_DISAGREEMENT = 0.4;

function signedPercent(value: number): string {
  return `${value >= 0 ? "+" : ""}${(value * 100).toFixed(2)}%`;
}

/**
 * What moved the forecast, as signed bars from a centre line.
 *
 * # Every bar is arithmetic, not narrative
 *
 * Each one is a term that was really in the sum: an ensemble member's
 * weighted share, the news adjustment that was applied, the shrink the
 * ensemble applies when its members disagree. Nothing is here because it
 * sounded like a plausible reason.
 *
 * When the bars do not account for the forecast, the gap is drawn as its own
 * row rather than absorbed. A bar chart that always adds up is easy to trust
 * and, when something is missing, wrong.
 */
export const AttributionPanel: React.FC<Props> = ({
  attribution,
  labels,
}) => {
  const factors = [...attribution.factors].sort(
    (left, right) => Math.abs(right.contribution) - Math.abs(left.contribution),
  );

  const unexplained = Math.abs(attribution.residual) >= 1e-6;

  // Scaled to the largest magnitude on either side, so a push and a drag of
  // equal size draw equal bars.
  const peak = Math.max(
    ...factors.map((factor) => Math.abs(factor.contribution)),
    Math.abs(attribution.residual),
    1e-6,
  );

  const row = (
    key: string,
    label: string,
    contribution: number,
    detail?: string,
    muted?: boolean,
  ) => {
    const positive = contribution >= 0;
    const width = (Math.abs(contribution) / peak) * 50;
    return (
      <li key={key} className={muted ? "is-muted" : undefined}>
        <span className="attribution__label">
          {label}
          {detail && <span className="muted small"> {detail}</span>}
        </span>
        {/* Bars grow out from a centre line, so which way a factor pushed is
            readable without reading the number. */}
        <span className="attribution__track">
          <span
            className={`attribution__fill ${positive ? "is-up" : "is-down"}`}
            style={{
              width: `${width}%`,
              left: positive ? "50%" : `${50 - width}%`,
            }}
          />
          <span className="attribution__axis" />
        </span>
        <span className={`attribution__value mono ${positive ? "up" : "down"}`}>
          {signedPercent(contribution)}
        </span>
      </li>
    );
  };

  return (
    <section className="attribution">
      <h4>{labels.title}</h4>
      <p className="muted small">{labels.intro}</p>

      <ul className="attribution__rows">
        {factors.map((factor) =>
          row(
            factor.key,
            factor.label,
            factor.contribution,
            factor.weight !== null && factor.weight !== undefined
              ? `${(factor.weight * 100).toFixed(0)}%`
              : undefined,
          ),
        )}

        {/* Drawn rather than folded in. Presenting a gap in the explanation
            as part of the explanation is the failure this guards against. */}
        {unexplained &&
          row("residual", labels.unexplained, attribution.residual, undefined, true)}
      </ul>

      {unexplained && <p className="muted small">{labels.unexplainedNote}</p>}

      <dl className="stat-list small">
        <div>
          <dt>{labels.ensembleBase}</dt>
          <dd className="mono">{signedPercent(attribution.ensemble_base)}</dd>
        </div>
        <div>
          <dt>{labels.finalForecast}</dt>
          <dd className="mono">{signedPercent(attribution.expected_return)}</dd>
        </div>
        <div>
          <dt>{labels.disagreement}</dt>
          <dd className="mono">
            {(attribution.disagreement * 100).toFixed(0)}%
          </dd>
        </div>
      </dl>

      {/* Worth saying out loud: a confident headline over models that
          disagree is exactly the case where the headline deserves less
          weight than it looks like it deserves. */}
      {attribution.disagreement >= HIGH_DISAGREEMENT && (
        <p className="feedback feedback--warn small">{labels.disagreementHigh}</p>
      )}
    </section>
  );
};
