import React, { useMemo, useState } from "react";

import { BarChart, type Bar } from "../charts/BarChart";
import { LineChart, type LinePoint } from "../charts/LineChart";
import type { PaperAccount } from "../../services/trading";

export interface EquityHistoryLabels {
  title: string;
  curve: string;
  periodChange: string;
  equity: string;
  cash: string;
  invested: string;
  startingBalance: string;
  empty: string;
  notEnoughYet: string;
  grouping: string;
  daily: string;
  weekly: string;
  monthly: string;
  bestPeriod: string;
  worstPeriod: string;
}

interface Props {
  account: PaperAccount | null;
  locale: string;
  labels: EquityHistoryLabels;
}

type Grouping = "daily" | "weekly" | "monthly";

/** The key a timestamp falls under, and how it is labelled. */
function bucketOf(time: number, grouping: Grouping, locale: string): [string, string] {
  const date = new Date(time);

  if (grouping === "monthly") {
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}`;
    return [key, date.toLocaleDateString(locale, { month: "short" })];
  }
  if (grouping === "weekly") {
    // Monday-anchored, so a week is a week rather than a rolling seven days
    // whose boundary moves with whenever the first sample happened to land.
    const monday = new Date(date);
    const offset = (date.getDay() + 6) % 7;
    monday.setDate(date.getDate() - offset);
    monday.setHours(0, 0, 0, 0);
    return [
      String(monday.getTime()),
      monday.toLocaleDateString(locale, { month: "numeric", day: "numeric" }),
    ];
  }
  const key = date.toISOString().slice(0, 10);
  return [key, date.toLocaleDateString(locale, { month: "numeric", day: "numeric" })];
}

/**
 * How the book has moved: the curve, and the change per period.
 *
 * # Two charts because they answer different questions
 *
 * The line says where the balance is and how it got there. The bars say which
 * periods made or lost money, which a rising line hides — a book can climb
 * steadily and still have had three bad months inside it.
 */
export const EquityHistoryPanel: React.FC<Props> = ({
  account,
  locale,
  labels,
}) => {
  const [grouping, setGrouping] = useState<Grouping>("daily");

  const money = (value: number) => {
    const currency = account?.base_currency ?? "JPY";
    try {
      return value.toLocaleString(locale, {
        style: "currency",
        currency,
        maximumFractionDigits: 0,
      });
    } catch {
      return `${Math.round(value).toLocaleString(locale)} ${currency}`;
    }
  };

  const history = account?.equity_history ?? [];

  const lines = useMemo(() => {
    const equity: LinePoint[] = [];
    const cash: LinePoint[] = [];

    for (const point of history) {
      const time = Date.parse(point.timestamp);
      if (!Number.isFinite(time)) continue;
      equity.push({ time, value: point.equity });
      cash.push({ time, value: point.cash });
    }
    return { equity, cash };
  }, [history]);

  /**
   * Change per period, from the last sample in each bucket.
   *
   * Last rather than mean: the balance is a level, not a rate, and averaging
   * the samples inside a day would report a number the account never held.
   */
  const bars = useMemo<Bar[]>(() => {
    if (history.length < 2) return [];

    const buckets = new Map<string, { label: string; last: number }>();
    for (const point of history) {
      const time = Date.parse(point.timestamp);
      if (!Number.isFinite(time)) continue;
      const [key, label] = bucketOf(time, grouping, locale);
      buckets.set(key, { label, last: point.equity });
    }

    const ordered = [...buckets.values()];
    if (ordered.length < 2) return [];

    return ordered.slice(1).map((entry, index) => ({
      label: entry.label,
      value: entry.last - ordered[index].last,
    }));
  }, [history, grouping, locale]);

  if (!account) {
    return (
      <section className="panel">
        <h2 className="panel__title">{labels.title}</h2>
        <p className="muted">{labels.empty}</p>
      </section>
    );
  }

  const best = bars.reduce<Bar | null>(
    (found, bar) => (!found || bar.value > found.value ? bar : found),
    null,
  );
  const worst = bars.reduce<Bar | null>(
    (found, bar) => (!found || bar.value < found.value ? bar : found),
    null,
  );

  return (
    <section className="panel">
      <h2 className="panel__title">{labels.title}</h2>

      <h4>{labels.curve}</h4>
      <LineChart
        series={[
          {
            label: labels.equity,
            colour: "var(--accent, #f0b90b)",
            points: lines.equity,
            filled: true,
          },
          { label: labels.cash, colour: "#5b8def", points: lines.cash },
        ]}
        locale={locale}
        format={money}
        baseline={account.initial_cash}
        baselineLabel={labels.startingBalance}
        empty={labels.notEnoughYet}
      />

      <div className="chart-heading">
        <h4>{labels.periodChange}</h4>
        <div className="chip-row" role="group" aria-label={labels.grouping}>
          {(["daily", "weekly", "monthly"] as Grouping[]).map((option) => (
            <button
              key={option}
              type="button"
              className={`chip ${grouping === option ? "chip--active" : ""}`}
              onClick={() => setGrouping(option)}
            >
              {labels[option]}
            </button>
          ))}
        </div>
      </div>

      <BarChart bars={bars} format={money} empty={labels.notEnoughYet} />

      {/* The extremes, because a bar chart shows the shape and a reader
          still wants the two numbers. */}
      {best && worst && bars.length > 1 && (
        <dl className="stat-grid">
          <div className="stat">
            <dt>{labels.bestPeriod}</dt>
            <dd className={`mono ${best.value >= 0 ? "up" : "down"}`}>
              {best.label} {money(best.value)}
            </dd>
          </div>
          <div className="stat">
            <dt>{labels.worstPeriod}</dt>
            <dd className={`mono ${worst.value >= 0 ? "up" : "down"}`}>
              {worst.label} {money(worst.value)}
            </dd>
          </div>
        </dl>
      )}
    </section>
  );
};
