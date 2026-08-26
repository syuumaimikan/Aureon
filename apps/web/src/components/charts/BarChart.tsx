import React from "react";

export interface Bar {
  label: string;
  value: number;
  /** Overrides the up/down colouring, for categorical series. */
  colour?: string;
}

interface Props {
  bars: Bar[];
  height?: number;
  format: (value: number) => string;
  empty: string;
  /** Show every label, or thin them out when there are many. */
  maxLabels?: number;
}

/**
 * Bars that can be negative, drawn from a zero line placed by the data.
 *
 * # Why the zero line is not at the bottom
 *
 * A loss drawn as a short upward bar reads as a small gain, which is the one
 * thing a chart of profit and loss must never do. So zero sits wherever the
 * data puts it, and losses hang below it.
 *
 * Unlike the line chart, this axis *is* anchored at zero — bar length encodes
 * magnitude, and a bar chart on a floating baseline makes a 1% difference
 * look like a doubling.
 */
export const BarChart: React.FC<Props> = ({
  bars,
  height = 160,
  format,
  empty,
  maxLabels = 12,
}) => {
  if (bars.length === 0) return <p className="muted small">{empty}</p>;

  const max = Math.max(0, ...bars.map((bar) => bar.value));
  const min = Math.min(0, ...bars.map((bar) => bar.value));
  const span = max - min || 1;

  const zeroY = (max / span) * height;
  const slot = 100 / bars.length;

  // With more bars than labels fit, show every nth rather than overlapping
  // them into an unreadable smear.
  const labelEvery = Math.max(1, Math.ceil(bars.length / maxLabels));

  return (
    <div className="bar-chart">
      <svg
        viewBox={`0 0 100 ${height}`}
        preserveAspectRatio="none"
        className="bar-chart__svg"
        style={{ height }}
        role="img"
      >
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
        {bars.map((bar, index) => {
          const barHeight = (Math.abs(bar.value) / span) * height;
          const top = bar.value >= 0 ? zeroY - barHeight : zeroY;
          return (
            <rect
              key={`${bar.label}-${index}`}
              x={index * slot + slot * 0.15}
              width={slot * 0.7}
              y={top}
              height={Math.max(barHeight, 0.4)}
              fill={
                bar.colour ??
                (bar.value >= 0 ? "var(--up, #26a69a)" : "var(--down, #ef5350)")
              }
            >
              <title>
                {bar.label}: {format(bar.value)}
              </title>
            </rect>
          );
        })}
      </svg>

      <div className="bar-chart__axis">
        {bars.map((bar, index) => (
          <span key={`${bar.label}-${index}`} className="bar-chart__tick">
            {index % labelEvery === 0 ? bar.label : ""}
          </span>
        ))}
      </div>
    </div>
  );
};
