import React, { useMemo, useState } from "react";

export interface LinePoint {
  /** Epoch milliseconds. */
  time: number;
  value: number;
}

export interface LineSeries {
  label: string;
  colour: string;
  points: LinePoint[];
  /** Fill the area beneath the line. */
  filled?: boolean;
}

interface Props {
  series: LineSeries[];
  height?: number;
  locale: string;
  /** Rendered on the axis and in the tooltip. */
  format: (value: number) => string;
  /**
   * A horizontal reference line — the starting balance, usually.
   *
   * Worth passing whenever one exists: an equity curve on a zoomed axis makes
   * a 2% move look like a collapse, and a line at the starting value is what
   * tells a reader which side of flat they are on.
   */
  baseline?: number;
  baselineLabel?: string;
  empty: string;
}

const PADDING = { top: 8, right: 8, bottom: 18, left: 52 };

/**
 * A time series, drawn as SVG.
 *
 * # The axis does not start at zero, and says so by drawing the baseline
 *
 * For money over time a zero-based axis is useless — a book worth ¥1,000,000
 * moving to ¥1,020,000 would render as a flat line. So the range is fitted to
 * the data, which exaggerates every wiggle, and the starting value is drawn
 * as an explicit reference so the exaggeration cannot be mistaken for drama.
 */
export const LineChart: React.FC<Props> = ({
  series,
  height = 180,
  locale,
  format,
  baseline,
  baselineLabel,
  empty,
}) => {
  const [hover, setHover] = useState<number | null>(null);

  const bounds = useMemo(() => {
    const points = series.flatMap((entry) => entry.points);
    if (points.length === 0) return null;

    const times = points.map((point) => point.time);
    const values = points.map((point) => point.value);
    // The baseline is included in the range, so a curve entirely above or
    // below it still shows it rather than pushing it off the chart.
    if (baseline !== undefined) values.push(baseline);

    const minValue = Math.min(...values);
    const maxValue = Math.max(...values);
    // A flat series has no range to scale by; a hair of padding keeps it a
    // line through the middle rather than a division by zero.
    const span = maxValue - minValue || Math.abs(maxValue) * 0.02 || 1;

    return {
      minTime: Math.min(...times),
      maxTime: Math.max(...times),
      minValue: minValue - span * 0.08,
      maxValue: maxValue + span * 0.08,
    };
  }, [series, baseline]);

  if (!bounds) return <p className="muted small">{empty}</p>;

  const width = 100;
  const plotWidth = width - PADDING.left / 6 - PADDING.right / 6;

  const x = (time: number) => {
    const range = bounds.maxTime - bounds.minTime || 1;
    return PADDING.left / 6 + ((time - bounds.minTime) / range) * plotWidth;
  };
  const y = (value: number) => {
    const range = bounds.maxValue - bounds.minValue || 1;
    const plotHeight = height - PADDING.top - PADDING.bottom;
    return PADDING.top + (1 - (value - bounds.minValue) / range) * plotHeight;
  };

  const path = (points: LinePoint[]) =>
    points
      .map((point, index) => `${index === 0 ? "M" : "L"}${x(point.time)},${y(point.value)}`)
      .join(" ");

  const longest = series.reduce(
    (best, entry) => (entry.points.length > best.points.length ? entry : best),
    series[0],
  );

  const hovered =
    hover !== null && longest.points[hover] ? longest.points[hover] : null;

  return (
    <div className="line-chart">
      <svg
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        className="line-chart__svg"
        style={{ height }}
        role="img"
        onMouseLeave={() => setHover(null)}
        onMouseMove={(event) => {
          const rect = event.currentTarget.getBoundingClientRect();
          const ratio = (event.clientX - rect.left) / rect.width;
          const index = Math.round(ratio * (longest.points.length - 1));
          setHover(Math.max(0, Math.min(longest.points.length - 1, index)));
        }}
      >
        {baseline !== undefined && (
          <line
            x1={x(bounds.minTime)}
            x2={x(bounds.maxTime)}
            y1={y(baseline)}
            y2={y(baseline)}
            stroke="currentColor"
            strokeWidth="0.3"
            strokeDasharray="2 2"
            opacity="0.45"
            vectorEffect="non-scaling-stroke"
          />
        )}

        {series.map((entry) => (
          <g key={entry.label}>
            {entry.filled && entry.points.length > 1 && (
              <path
                d={`${path(entry.points)} L${x(
                  entry.points[entry.points.length - 1].time,
                )},${y(bounds.minValue)} L${x(entry.points[0].time)},${y(
                  bounds.minValue,
                )} Z`}
                fill={entry.colour}
                opacity="0.12"
              />
            )}
            <path
              d={path(entry.points)}
              fill="none"
              stroke={entry.colour}
              strokeWidth="1.6"
              vectorEffect="non-scaling-stroke"
              strokeLinejoin="round"
            />
          </g>
        ))}

        {hovered && (
          <line
            x1={x(hovered.time)}
            x2={x(hovered.time)}
            y1={PADDING.top}
            y2={height - PADDING.bottom}
            stroke="currentColor"
            strokeWidth="0.3"
            opacity="0.5"
            vectorEffect="non-scaling-stroke"
          />
        )}
      </svg>

      <div className="line-chart__footer">
        <span className="muted small">
          {new Date(bounds.minTime).toLocaleDateString(locale)}
        </span>
        {/* The hovered figure replaces the legend rather than sitting beside
            it: the panel is narrow, and a reader inspecting a point is not
            reading the legend at that moment. */}
        {hovered ? (
          <span className="mono small">
            {new Date(hovered.time).toLocaleString(locale)} ·{" "}
            {format(hovered.value)}
          </span>
        ) : (
          <span className="line-chart__legend">
            {series.map((entry) => (
              <span key={entry.label}>
                <span
                  className="line-chart__swatch"
                  style={{ background: entry.colour }}
                />
                {entry.label}
              </span>
            ))}
            {baselineLabel && (
              <span className="muted">
                <span className="line-chart__swatch line-chart__swatch--dashed" />
                {baselineLabel}
              </span>
            )}
          </span>
        )}
        <span className="muted small">
          {new Date(bounds.maxTime).toLocaleDateString(locale)}
        </span>
      </div>
    </div>
  );
};
