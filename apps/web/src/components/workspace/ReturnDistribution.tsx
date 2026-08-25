import React from "react";

import type { ReturnDistribution as Distribution } from "../../services/trading";

export interface ReturnDistributionLabels {
  title: string;
  /** Says the histogram restates the interval rather than measuring anything. */
  derivedNote: string;
  odds: string;
  worseThan: string;
  betterThan: string;
  chanceAbove: string;
  chanceBelow: string;
}

interface Props {
  distribution: Distribution;
  labels: ReturnDistributionLabels;
}

function percent(value: number, digits = 0): string {
  return `${value >= 0 ? "+" : ""}${(value * 100).toFixed(digits)}%`;
}

/**
 * The forecast's shape, as a histogram and a set of odds.
 *
 * # Why it says where it came from
 *
 * A histogram looks like measured data. This one is the stated interval
 * redrawn, and the note under the title says so — presenting a restatement
 * with the visual authority of a measurement is the kind of quiet
 * overclaiming this codebase exists to avoid.
 */
export const ReturnDistributionPanel: React.FC<Props> = ({
  distribution,
  labels,
}) => {
  // Scaled to the tallest bar rather than to 1.0. A distribution whose peak
  // is 35% would otherwise render as a row of stubs, and the shape is the
  // whole point of drawing it.
  const peak = Math.max(
    ...distribution.buckets.map((bucket) => bucket.probability),
    0.0001,
  );

  const edge = (bucket: Distribution["buckets"][number]) => {
    if (bucket.lower === null) return `${labels.worseThan} ${percent(bucket.upper ?? 0)}`;
    if (bucket.upper === null) return `${labels.betterThan} ${percent(bucket.lower)}`;
    return `${percent(bucket.lower)} … ${percent(bucket.upper)}`;
  };

  return (
    <section className="return-distribution">
      <h4>{labels.title}</h4>
      {distribution.source === "interval_normal" && (
        <p className="muted small">{labels.derivedNote}</p>
      )}

      <ul className="return-distribution__bars">
        {distribution.buckets.map((bucket, index) => {
          // Loss buckets take the down colour, gains the up colour, so the
          // shape reads before any label does.
          const losing = (bucket.upper ?? Infinity) <= 0;
          return (
            <li key={index}>
              <span className="return-distribution__label mono">{edge(bucket)}</span>
              <span className="return-distribution__track">
                <span
                  className={`return-distribution__fill ${losing ? "is-down" : "is-up"}`}
                  style={{ width: `${(bucket.probability / peak) * 100}%` }}
                />
              </span>
              <span className="return-distribution__value mono">
                {(bucket.probability * 100).toFixed(1)}%
              </span>
            </li>
          );
        })}
      </ul>

      <h4>{labels.odds}</h4>
      <ul className="threshold-list">
        {distribution.thresholds.map((entry) => (
          <li key={`${entry.threshold}-${entry.above}`}>
            <span className="muted small">
              {entry.above ? labels.chanceAbove : labels.chanceBelow}{" "}
              {/* Unsigned for the downside rows: the label already says
                  "losing", and "losing more than -10%" reads as a double
                  negative on the one figure people scan for risk. */}
              <span className="mono">
                {entry.above
                  ? percent(entry.threshold)
                  : `${(Math.abs(entry.threshold) * 100).toFixed(0)}%`}
              </span>
            </span>
            <strong className={`mono ${entry.above ? "up" : "down"}`}>
              {(entry.probability * 100).toFixed(1)}%
            </strong>
          </li>
        ))}
      </ul>
    </section>
  );
};
