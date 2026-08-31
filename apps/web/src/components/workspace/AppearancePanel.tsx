import React, { useEffect, useState } from "react";

import { LANGUAGES, type SupportedLanguage } from "../../i18n";
import {
  Appearance,
  CHART_STYLES,
  Density,
  PriceColors,
  Theme,
  updateSettings,
  type Account,
} from "../../services/account";

const THEMES: Theme[] = ["system", "dark", "light"];
const DENSITIES: Density[] = ["comfortable", "compact"];
const PRICE_COLORS: PriceColors[] = ["green_up", "red_up", "colorblind"];

/** Panels the user can reorder or hide, in their default order. */
/**
 * The panels the sidebar actually draws.
 *
 * Only these, because ordering and hiding apply to the sidebar and nothing
 * else. Listing a panel that now lives on My Page would offer a control that
 * silently does nothing — worse than not offering it.
 */
const PANELS = ["ai", "trade", "bots", "backtest", "wire", "news"] as const;

interface AppearancePanelProps {
  account: Account | null;
  language: SupportedLanguage;
  onLanguageChange: (next: SupportedLanguage) => void;
  onSaved: () => void;
  /**
   * The draft being edited, or `null` once it matches what is saved.
   *
   * Lifted so the workspace can render the draft immediately. Choosing a theme
   * you cannot see until you press save is not a choice, it is a guess.
   */
  onDraftChange: (draft: Appearance | null) => void;
  labels: Record<string, string>;
  panelLabels: Record<string, string>;
}

/**
 * Look and layout.
 *
 * Stored on the account rather than in browser storage, so a workspace
 * arranged on a desktop is the one that greets you on a phone. Everything here
 * is presentation: a hidden panel is still evaluated, it is simply not drawn,
 * which is what makes it safe to let the layout be fully user-controlled.
 */
export const AppearancePanel: React.FC<AppearancePanelProps> = ({
  account,
  language,
  onLanguageChange,
  onSaved,
  onDraftChange,
  labels,
  panelLabels,
}) => {
  const [draft, setDraft] = useState<Appearance | null>(
    account?.settings.appearance ?? null,
  );
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    if (account) setDraft(account.settings.appearance);
  }, [account]);

  if (!account || !draft) {
    return (
      <section className="panel appearance-panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        {/* The language picker works signed out; the rest needs somewhere to
            save to. */}
        <label className="builder-full">
          {labels.language}
          <select
            value={language}
            onChange={(event) =>
              onLanguageChange(event.target.value as SupportedLanguage)
            }
          >
            {LANGUAGES.map((entry) => (
              <option key={entry.code} value={entry.code}>
                {entry.label}
              </option>
            ))}
          </select>
        </label>
        <p className="muted small">{labels.signInToSave}</p>
      </section>
    );
  }

  const patch = (changes: Partial<Appearance>) => {
    const next = { ...draft, ...changes };
    setDraft(next);
    onDraftChange(next);
  };

  const move = (id: string, delta: number) => {
    const order = draft.panel_order.filter((value) =>
      (PANELS as readonly string[]).includes(value),
    );
    const index = order.indexOf(id);
    const target = index + delta;
    if (index < 0 || target < 0 || target >= order.length) return;
    const next = [...order];
    [next[index], next[target]] = [next[target], next[index]];
    patch({ panel_order: next });
  };

  const toggleHidden = (id: string) =>
    patch({
      hidden_panels: draft.hidden_panels.includes(id)
        ? draft.hidden_panels.filter((value) => value !== id)
        : [...draft.hidden_panels, id],
    });

  const save = async () => {
    setBusy(true);
    setMessage(null);
    try {
      await updateSettings({
        ...account.settings,
        language,
        appearance: draft,
      });
      setMessage(labels.saved);
      // The draft is now what is stored, so stop overriding.
      onDraftChange(null);
      onSaved();
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const ordered = draft.panel_order.filter((id) =>
    (PANELS as readonly string[]).includes(id),
  );
  // A panel added after this layout was saved is appended rather than lost.
  const missing = PANELS.filter((id) => !ordered.includes(id));
  const rows = [...ordered, ...missing];

  return (
    <section className="panel appearance-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
      </header>
      <p className="muted small">{labels.hint}</p>

      <label className="builder-full">
        {labels.language}
        <select
          value={language}
          onChange={(event) =>
            onLanguageChange(event.target.value as SupportedLanguage)
          }
        >
          {LANGUAGES.map((entry) => (
            <option key={entry.code} value={entry.code}>
              {entry.label}
            </option>
          ))}
        </select>
      </label>
      <p className="muted small">{labels.contentLanguageNote}</p>

      <div className="builder-grid">
        <label>
          {labels.theme}
          <select
            value={draft.theme}
            onChange={(event) => patch({ theme: event.target.value as Theme })}
          >
            {THEMES.map((theme) => (
              <option key={theme} value={theme}>
                {labels[`theme_${theme}`] ?? theme}
              </option>
            ))}
          </select>
        </label>

        <label>
          {labels.density}
          <select
            value={draft.density}
            onChange={(event) =>
              patch({ density: event.target.value as Density })
            }
          >
            {DENSITIES.map((density) => (
              <option key={density} value={density}>
                {labels[`density_${density}`] ?? density}
              </option>
            ))}
          </select>
        </label>

        <label>
          {labels.fontSize}
          <input
            type="number"
            min={11}
            max={22}
            value={draft.font_size}
            onChange={(event) =>
              patch({ font_size: Number(event.target.value) || 14 })
            }
          />
        </label>

        <label>
          {labels.accent}
          <input
            type="color"
            value={draft.accent}
            onChange={(event) => patch({ accent: event.target.value })}
          />
        </label>
      </div>

      <label className="builder-full">
        {labels.priceColors}
        <select
          value={draft.price_colors}
          onChange={(event) =>
            patch({ price_colors: event.target.value as PriceColors })
          }
        >
          {PRICE_COLORS.map((choice) => (
            <option key={choice} value={choice}>
              {labels[`colors_${choice}`] ?? choice}
            </option>
          ))}
        </select>
      </label>
      <p className="muted small">{labels.priceColorsHint}</p>

      <div className="checkbox-row">
        <label className="muted small">
          <input
            type="checkbox"
            checked={draft.show_forecast}
            onChange={(event) => patch({ show_forecast: event.target.checked })}
          />
          {labels.showForecast}
        </label>
        <label className="muted small">
          <input
            type="checkbox"
            checked={draft.show_volume}
            onChange={(event) => patch({ show_volume: event.target.checked })}
          />
          {labels.showVolume}
        </label>
      </div>

      <h4>{labels.chartStyle}</h4>
      <p className="muted small">{labels.chartStyleHint}</p>
      <div className="chip-row">
        {CHART_STYLES.map((style) => (
          <button
            key={style}
            type="button"
            className={`chip ${draft.chart_style === style ? "chip--active" : ""}`}
            onClick={() => patch({ chart_style: style })}
          >
            {labels[`chartStyle_${style}`] ?? style}
          </button>
        ))}
      </div>
      {/* Both derived styles change what the bars mean, not just how they
          look, and neither is self-explanatory from its name. */}
      {(draft.chart_style === "heikin_ashi" || draft.chart_style === "renko") && (
        <p className="muted small">{labels.chartStyleDerivedHint}</p>
      )}

      <h4>{labels.panels}</h4>
      <p className="muted small">{labels.panelsHint}</p>
      <ul className="panel-order">
        {rows.map((id, index) => {
          const hidden = draft.hidden_panels.includes(id);
          return (
            <li key={id} className={hidden ? "panel-order__row is-hidden" : "panel-order__row"}>
              <span>{panelLabels[id] ?? id}</span>
              <button
                type="button"
                className="chip chip--small"
                onClick={() => move(id, -1)}
                disabled={index === 0}
                aria-label={labels.moveUp}
              >
                ↑
              </button>
              <button
                type="button"
                className="chip chip--small"
                onClick={() => move(id, 1)}
                disabled={index === rows.length - 1}
                aria-label={labels.moveDown}
              >
                ↓
              </button>
              <button
                type="button"
                className="chip chip--small"
                onClick={() => toggleHidden(id)}
              >
                {hidden ? labels.show : labels.hide}
              </button>
            </li>
          );
        })}
      </ul>

      <div className="bot-card__meta">
        <button type="button" className="chip chip--active" onClick={save} disabled={busy}>
          {busy ? labels.saving : labels.save}
        </button>
        <button
          type="button"
          className="chip"
          onClick={() => {
            setDraft(account.settings.appearance);
            onDraftChange(null);
          }}
          disabled={busy}
        >
          {labels.revert}
        </button>
      </div>

      {message && <p className="muted small">{message}</p>}
    </section>
  );
};
