import React, { useEffect, useState } from "react";

import type { ContentLanguage } from "../../i18n";

import {
  GoalResponse,
  ProjectionResponse,
  assessGoal,
  projectPortfolio,
} from "../../services/account";

interface GoalPanelProps {
  /** Content language for the server, not the UI language. */
  language: ContentLanguage;
  labels: {
    title: string;
    projectionTitle: string;
    horizon: string;
    years: string;
    monthly: string;
    target: string;
    assess: string;
    assessing: string;
    goalName: string;
    now: string;
    median: string;
    range: string;
    chanceOfLoss: string;
    chanceOfTarget: string;
    perYear: string;
    required: string;
    requiredWithDeposits: string;
    riskPerTrade: string;
    planActive: string;
    planInactive: string;
    feasibility: Record<string, string>;
  };
  locale: string;
}

function money(value: number, locale: string): string {
  return value.toLocaleString(locale, { maximumFractionDigits: 0 });
}

/**
 * What the portfolio is worth, what it might be worth later, and what a goal
 * would take.
 *
 * The projection is drawn as a band rather than a line because a single
 * number implies a precision that does not exist — the gap between the 5th and
 * 95th percentile is usually the most important thing here.
 */
export const GoalPanel: React.FC<GoalPanelProps> = ({
  language,
  labels,
  locale,
}) => {
  const [projection, setProjection] = useState<ProjectionResponse | null>(null);
  const [years, setYears] = useState(3);
  const [monthly, setMonthly] = useState(0);
  const [target, setTarget] = useState("");
  const [goal, setGoal] = useState<GoalResponse | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    projectPortfolio({
      years,
      monthlyContribution: monthly > 0 ? monthly : undefined,
      targetAmount: Number(target) > 0 ? Number(target) : undefined,
    })
      .then((value) => {
        if (!cancelled) setProjection(value);
      })
      .catch(() => {
        if (!cancelled) setProjection(null);
      });
    return () => {
      cancelled = true;
    };
  }, [years, monthly, target]);

  const runAssessment = async () => {
    const amount = Number(target);
    if (!(amount > 0)) return;

    setBusy(true);
    try {
      const deadline = new Date();
      deadline.setFullYear(deadline.getFullYear() + years);
      setGoal(
        await assessGoal({
          name: labels.goalName,
          targetAmount: amount,
          deadline: deadline.toISOString(),
          monthlyContribution: monthly > 0 ? monthly : undefined,
          instruments: [
            { symbol: "AAPL", asset_class: "stock", exchange: "NASDAQ" },
          ],
        }),
      );
    } catch {
      setGoal(null);
    } finally {
      setBusy(false);
    }
  };

  const bands = projection?.projection;

  return (
    <section className="panel goal-panel">
      <header className="panel__header">
        <h3>{labels.projectionTitle}</h3>
        {projection && (
          <span className="mono">
            {money(projection.current_value, locale)}
          </span>
        )}
      </header>

      <div className="goal-panel__controls">
        <label className="field field--inline">
          <span>{labels.horizon}</span>
          <select
            value={years}
            onChange={(event) => setYears(Number(event.target.value))}
          >
            {[1, 2, 3, 5, 10, 20].map((value) => (
              <option key={value} value={value}>
                {value} {labels.years}
              </option>
            ))}
          </select>
        </label>

        <label className="field field--inline">
          <span>{labels.monthly}</span>
          <input
            type="number"
            min={0}
            step={100}
            value={monthly}
            onChange={(event) => setMonthly(Number(event.target.value))}
            style={{ width: 96 }}
          />
        </label>
      </div>

      {bands && (
        <>
          {/*
            A stacked bar reads the distribution faster than five numbers:
            the wide pale section is the plausible range, the marker the median.
          */}
          <div className="projection-band" aria-hidden="true">
            <span
              className="projection-band__inner"
              style={{
                left: `${((bands.p25 - bands.p5) / (bands.p95 - bands.p5)) * 100}%`,
                width: `${((bands.p75 - bands.p25) / (bands.p95 - bands.p5)) * 100}%`,
              }}
            />
            <span
              className="projection-band__median"
              style={{
                left: `${((bands.median - bands.p5) / (bands.p95 - bands.p5)) * 100}%`,
              }}
            />
          </div>

          <dl className="stat-list stat-list--compact">
            <div>
              <dt>{labels.now}</dt>
              <dd className="mono">{money(bands.starting_value, locale)}</dd>
            </div>
            <div>
              <dt>{labels.median}</dt>
              <dd className="mono up">{money(bands.median, locale)}</dd>
            </div>
            <div>
              <dt>{labels.range}</dt>
              <dd className="mono small">
                {money(bands.p5, locale)} – {money(bands.p95, locale)}
              </dd>
            </div>
            <div>
              <dt>{labels.perYear}</dt>
              <dd className="mono">
                {(bands.median_annualized_return * 100).toFixed(1)}%
              </dd>
            </div>
            <div>
              <dt>{labels.chanceOfLoss}</dt>
              <dd
                className={`mono ${bands.probability_of_loss > 0.35 ? "down" : ""}`}
              >
                {(bands.probability_of_loss * 100).toFixed(0)}%
              </dd>
            </div>
            {projection.probability_of_reaching_target !== null && (
              <div>
                <dt>{labels.chanceOfTarget}</dt>
                <dd className="mono">
                  {(projection.probability_of_reaching_target * 100).toFixed(0)}%
                </dd>
              </div>
            )}
          </dl>

          <p className="muted small">
            {language === "ja" ? projection.caveat_ja : projection.caveat_en}
          </p>
        </>
      )}

      <h4>{labels.title}</h4>
      <label className="field field--inline">
        <span>{labels.target}</span>
        <input
          type="number"
          min={0}
          step={1000}
          value={target}
          onChange={(event) => setTarget(event.target.value)}
          style={{ width: 120 }}
        />
        <button
          type="button"
          className="chip"
          onClick={runAssessment}
          disabled={busy || !(Number(target) > 0)}
        >
          {busy ? labels.assessing : labels.assess}
        </button>
      </label>

      {goal && (
        <div
          className={`verdict verdict--${
            goal.assessment.feasibility === "unrealistic" ||
            goal.assessment.feasibility === "expired"
              ? "blocked"
              : "ok"
          }`}
        >
          <strong>
            {labels.feasibility[goal.assessment.feasibility] ??
              goal.assessment.feasibility}
          </strong>
          <p>
            {language === "ja"
              ? goal.assessment.summary_ja
              : goal.assessment.summary_en}
          </p>

          <dl className="stat-list stat-list--compact">
            <div>
              <dt>{labels.required}</dt>
              <dd className="mono">
                {(goal.assessment.required_annualized_return * 100).toFixed(1)}%
              </dd>
            </div>
            {goal.assessment.total_planned_contributions > 0 && (
              <div>
                <dt>{labels.requiredWithDeposits}</dt>
                <dd className="mono up">
                  {(
                    goal.assessment
                      .required_annualized_return_with_contributions * 100
                  ).toFixed(1)}
                  %
                </dd>
              </div>
            )}
            <div>
              <dt>{labels.riskPerTrade}</dt>
              <dd className="mono">
                {(goal.assessment.risk_fraction_per_trade * 100).toFixed(2)}%
              </dd>
            </div>
          </dl>

          <p className={goal.plan.enabled ? "up small" : "muted small"}>
            {goal.plan.enabled ? labels.planActive : labels.planInactive}
          </p>

          <ul className="driver-list">
            {(language === "ja"
              ? goal.assessment.notes_ja
              : goal.assessment.notes_en
            ).map((note) => (
              <li key={note}>{note}</li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
};
