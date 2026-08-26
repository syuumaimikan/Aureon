import React from "react";

import type { AnnualReport, LedgerResult, Position } from "../../services/crypto";
import { LineChart } from "../charts/LineChart";

export interface TaxChartLabels {
  cumulative: string;
  cumulativeNote: string;
  gainByYear: string;
  gainByAsset: string;
  allocation: string;
  realizedGain: string;
  income: string;
  noData: string;
  unpricedNote: string;
}

/**
 * Charts drawn as plain SVG.
 *
 * No charting library: these are three bar charts over at most a few dozen
 * values, and a dependency that ships its own layout engine and event system
 * is a poor trade for that. It also keeps every colour on the app's own
 * tokens, so the charts follow the theme rather than fighting it.
 */

/** A colour ramp for categorical bars, cycled when there are more than six. */
const SERIES_COLORS = [
  "#f0b90b",
  "#26a69a",
  "#5b8def",
  "#b57edc",
  "#ef5350",
  "#8697ad",
];

function money(value: number, locale: string, currency: string): string {
  try {
    return value.toLocaleString(locale, {
      style: "currency",
      currency,
      maximumFractionDigits: 0,
    });
  } catch {
    return `${Math.round(value).toLocaleString(locale)} ${currency}`;
  }
}

/**
 * A bar chart whose bars can be negative.
 *
 * The zero line is placed by the data rather than pinned to the bottom: a
 * loss drawn as a short upward bar would read as a small gain, which is the
 * one thing a chart of realised gains must never do.
 */
const SignedBars: React.FC<{
  data: Array<{ label: string; value: number; color?: string }>;
  locale: string;
  currency: string;
  height?: number;
}> = ({ data, locale, currency, height = 160 }) => {
  if (data.length === 0) return null;

  const max = Math.max(0, ...data.map((entry) => entry.value));
  const min = Math.min(0, ...data.map((entry) => entry.value));
  const span = max - min || 1;

  // Where zero sits, as a fraction from the top.
  const zeroY = (max / span) * height;
  const barWidth = 100 / data.length;

  return (
    <div className="mini-chart">
      <svg
        viewBox={`0 0 100 ${height}`}
        preserveAspectRatio="none"
        role="img"
        className="mini-chart__svg"
        style={{ height }}
      >
        {/* The zero line, drawn first so bars sit over it. */}
        <line
          x1="0"
          x2="100"
          y1={zeroY}
          y2={zeroY}
          stroke="currentColor"
          strokeWidth="0.4"
          opacity="0.4"
          vectorEffect="non-scaling-stroke"
        />
        {data.map((entry, index) => {
          const barHeight = (Math.abs(entry.value) / span) * height;
          const y = entry.value >= 0 ? zeroY - barHeight : zeroY;
          return (
            <rect
              key={entry.label}
              x={index * barWidth + barWidth * 0.15}
              width={barWidth * 0.7}
              y={y}
              height={Math.max(barHeight, 0.5)}
              fill={
                entry.color ??
                (entry.value >= 0 ? "var(--up, #26a69a)" : "var(--down, #ef5350)")
              }
            >
              <title>
                {entry.label}: {money(entry.value, locale, currency)}
              </title>
            </rect>
          );
        })}
      </svg>

      <div className="mini-chart__axis">
        {data.map((entry) => (
          <span key={entry.label} className="mini-chart__tick">
            {entry.label}
          </span>
        ))}
      </div>
    </div>
  );
};

/** A single stacked bar showing each asset's share. */
const AllocationBar: React.FC<{
  data: Array<{ label: string; value: number }>;
  locale: string;
  currency: string;
}> = ({ data, locale, currency }) => {
  const total = data.reduce((sum, entry) => sum + entry.value, 0);
  if (total <= 0) return null;

  return (
    <div className="allocation">
      <div className="allocation__bar">
        {data.map((entry, index) => (
          <span
            key={entry.label}
            className="allocation__slice"
            style={{
              width: `${(entry.value / total) * 100}%`,
              background: SERIES_COLORS[index % SERIES_COLORS.length],
            }}
            title={`${entry.label}: ${money(entry.value, locale, currency)}`}
          />
        ))}
      </div>
      <ul className="allocation__legend">
        {data.map((entry, index) => (
          <li key={entry.label}>
            <span
              className="allocation__swatch"
              style={{ background: SERIES_COLORS[index % SERIES_COLORS.length] }}
            />
            {entry.label}
            <span className="muted small">
              {" "}
              {((entry.value / total) * 100).toFixed(1)}%
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
};

interface Props {
  ledger: LedgerResult | null;
  report: AnnualReport | null;
  positions: Position[];
  /** Assets nothing could price, so a chart is never quietly partial. */
  unpriced: string[];
  locale: string;
  labels: TaxChartLabels;
}

export const TaxCharts: React.FC<Props> = ({
  ledger,
  report,
  positions,
  unpriced,
  locale,
  labels,
}) => {
  const currency = ledger?.settings.base_currency ?? "JPY";

  const byYear = (ledger?.years ?? []).map((entry) => ({
    label: String(entry.report.year),
    value: Number(entry.report.realized_gain),
  }));

  // Largest absolute first: on a gains chart the outliers are the story, and
  // alphabetical order buries them among assets that barely moved.
  const byAsset = (report?.by_asset ?? [])
    .map((entry) => ({ label: entry.asset, value: Number(entry.gain) }))
    .sort((left, right) => Math.abs(right.value) - Math.abs(left.value))
    .slice(0, 12);

  const allocation = positions
    .map((position) => ({
      label: position.asset,
      value: Number(position.value ?? 0),
    }))
    .filter((entry) => entry.value > 0)
    .sort((left, right) => right.value - left.value);

  // Held but unpriced is a different state from holding nothing, and the
  // section has to appear to say so. Skipping it when every position is
  // unpriced would show a blank where an allocation belongs, with no reason
  // given -- which is what "nothing to chart" would wrongly imply.
  const hasPositions = positions.length > 0;

  const nothing =
    byYear.length === 0 && byAsset.length === 0 && !hasPositions;

  if (nothing) {
    return <p className="muted small">{labels.noData}</p>;
  }

  return (
    <div className="tax-charts">
      {byYear.length > 0 && (
        <section>
          <h3 className="panel__subtitle">{labels.gainByYear}</h3>
          <SignedBars data={byYear} locale={locale} currency={currency} />
        </section>
      )}

      {/* The running total, which the per-year bars do not show: a run of
          good years and a run of bad ones can net to the same place, and
          which order they came in is the part that matters. */}
      {byYear.length > 1 && (
        <section>
          <h3 className="panel__subtitle">{labels.cumulative}</h3>
          <LineChart
            series={[
              {
                label: labels.realizedGain,
                colour: "var(--accent, #f0b90b)",
                filled: true,
                points: byYear.reduce<
                  Array<{ time: number; value: number }>
                >((points, entry) => {
                  const running =
                    (points[points.length - 1]?.value ?? 0) + entry.value;
                  // Anchored to the year end, so the axis reads as time.
                  points.push({
                    time: Date.parse(`${entry.label}-12-31T00:00:00Z`),
                    value: running,
                  });
                  return points;
                }, []),
              },
            ]}
            locale={locale}
            format={(value) => money(value, locale, currency)}
            baseline={0}
            empty={labels.noData}
          />
          <p className="muted small">{labels.cumulativeNote}</p>
        </section>
      )}

      {byAsset.length > 0 && (
        <section>
          <h3 className="panel__subtitle">{labels.gainByAsset}</h3>
          <SignedBars data={byAsset} locale={locale} currency={currency} />
        </section>
      )}

      {hasPositions && (
        <section>
          <h3 className="panel__subtitle">{labels.allocation}</h3>
          {allocation.length > 0 && (
            <AllocationBar
              data={allocation}
              locale={locale}
              currency={currency}
            />
          )}
          {/* Named, because a share-of-total chart that silently omits an
              asset shows percentages that do not describe the real book —
              and when nothing can be priced, this note is the whole of what
              the section has to say. */}
          {unpriced.length > 0 && (
            <p className="muted small">
              {labels.unpricedNote}: {unpriced.join(", ")}
            </p>
          )}
        </section>
      )}
    </div>
  );
};
