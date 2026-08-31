import React, { useEffect, useRef, useState } from "react";

import { INDICATOR_CATALOG } from "../../services/indicators";

export interface IndicatorPickerLabels {
  title: string;
  none: string;
  clear: string;
  overlays: string;
  oscillators: string;
  full: string;
  catalog: Record<string, string>;
}

interface IndicatorPickerProps {
  selected: string[];
  onToggle: (spec: string) => void;
  onClear: () => void;
  oscillatorsFull: boolean;
  labels: IndicatorPickerLabels;
}

/**
 * The indicator menu.
 *
 * A popover rather than a row of chips: sixteen indicators would take the
 * whole toolbar, and the common case is a user who has already chosen two and
 * wants them out of the way. The count on the button is what makes the closed
 * state informative.
 */
export const IndicatorPicker: React.FC<IndicatorPickerProps> = ({
  selected,
  onToggle,
  onClear,
  oscillatorsFull,
  labels,
}) => {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  // Close on an outside click or Escape. Without both, the popover covers the
  // chart and the only way out is to find the button again.
  useEffect(() => {
    if (!open) return;

    const onPointerDown = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };

    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const overlays = INDICATOR_CATALOG.filter((entry) => entry.pane === "overlay");
  const oscillators = INDICATOR_CATALOG.filter(
    (entry) => entry.pane === "oscillator",
  );

  const row = (entry: (typeof INDICATOR_CATALOG)[number]) => {
    const active = selected.includes(entry.spec);
    // Only oscillators can be blocked, and never one that is already on —
    // the user must always be able to switch something off.
    const blocked = !active && entry.pane === "oscillator" && oscillatorsFull;

    return (
      <label
        key={entry.spec}
        className={`indicator-picker__row ${blocked ? "is-blocked" : ""}`}
        title={blocked ? labels.full : undefined}
      >
        <input
          type="checkbox"
          checked={active}
          disabled={blocked}
          onChange={() => onToggle(entry.spec)}
        />
        <span>{labels.catalog[entry.labelKey] ?? entry.fallback}</span>
      </label>
    );
  };

  return (
    <div className="indicator-picker" ref={rootRef}>
      <button
        type="button"
        className={`chip ${selected.length > 0 ? "chip--active" : ""}`}
        aria-expanded={open}
        aria-haspopup="true"
        onClick={() => setOpen((value) => !value)}
      >
        {labels.title}
        {selected.length > 0 ? ` · ${selected.length}` : ""}
      </button>

      {open && (
        <div className="indicator-picker__menu" role="dialog" aria-label={labels.title}>
          <p className="indicator-picker__heading">{labels.overlays}</p>
          {overlays.map(row)}

          <p className="indicator-picker__heading">{labels.oscillators}</p>
          {oscillators.map(row)}

          <button
            type="button"
            className="indicator-picker__clear"
            onClick={onClear}
            disabled={selected.length === 0}
          >
            {selected.length === 0 ? labels.none : labels.clear}
          </button>
        </div>
      )}
    </div>
  );
};
