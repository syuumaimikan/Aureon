import React from "react";

import { DRAWING_COLORS, type DrawingKind } from "./drawings";

export interface DrawingToolbarLabels {
  cursor: string;
  trendline: string;
  horizontal: string;
  vertical: string;
  ray: string;
  rectangle: string;
  fibonacci: string;
  label: string;
  deleteSelected: string;
  clearAll: string;
  confirmClear: string;
  color: string;
}

interface Props {
  tool: DrawingKind | null;
  color: string;
  hasSelection: boolean;
  count: number;
  labels: DrawingToolbarLabels;
  onToolChange: (tool: DrawingKind | null) => void;
  onColorChange: (color: string) => void;
  onDeleteSelected: () => void;
  onClearAll: () => void;
}

/** Glyphs, so the strip stays narrow enough to sit beside the chart. */
const TOOLS: Array<{ kind: DrawingKind; glyph: string; key: keyof DrawingToolbarLabels }> = [
  { kind: "trendline", glyph: "╱", key: "trendline" },
  { kind: "ray", glyph: "→", key: "ray" },
  { kind: "horizontal", glyph: "─", key: "horizontal" },
  { kind: "vertical", glyph: "│", key: "vertical" },
  { kind: "rectangle", glyph: "▭", key: "rectangle" },
  { kind: "fibonacci", glyph: "≡", key: "fibonacci" },
  { kind: "label", glyph: "◉", key: "label" },
];

export const DrawingToolbar: React.FC<Props> = ({
  tool,
  color,
  hasSelection,
  count,
  labels,
  onToolChange,
  onColorChange,
  onDeleteSelected,
  onClearAll,
}) => (
  <div className="drawing-toolbar" role="toolbar" aria-label={labels.trendline}>
    {/* The cursor is a tool like any other, and it is first, because
        "stop drawing" is the thing a user reaches for most often. */}
    <button
      type="button"
      className={`drawing-toolbar__item ${tool === null ? "is-active" : ""}`}
      title={labels.cursor}
      aria-pressed={tool === null}
      onClick={() => onToolChange(null)}
    >
      ⌖
    </button>

    {TOOLS.map((entry) => (
      <button
        key={entry.kind}
        type="button"
        className={`drawing-toolbar__item ${tool === entry.kind ? "is-active" : ""}`}
        title={labels[entry.key]}
        aria-pressed={tool === entry.kind}
        onClick={() => onToolChange(tool === entry.kind ? null : entry.kind)}
      >
        {entry.glyph}
      </button>
    ))}

    <div className="drawing-toolbar__divider" />

    <div className="drawing-toolbar__colors" role="group" aria-label={labels.color}>
      {DRAWING_COLORS.map((entry) => (
        <button
          key={entry}
          type="button"
          className={`drawing-toolbar__swatch ${color === entry ? "is-active" : ""}`}
          style={{ background: entry }}
          aria-label={entry}
          aria-pressed={color === entry}
          onClick={() => onColorChange(entry)}
        />
      ))}
    </div>

    <div className="drawing-toolbar__divider" />

    <button
      type="button"
      className="drawing-toolbar__item"
      title={labels.deleteSelected}
      disabled={!hasSelection}
      onClick={onDeleteSelected}
    >
      ⌫
    </button>
    <button
      type="button"
      className="drawing-toolbar__item"
      title={labels.clearAll}
      disabled={count === 0}
      onClick={() => {
        // Confirmed because it removes work that took real effort to place,
        // and there is no undo.
        if (window.confirm(labels.confirmClear)) onClearAll();
      }}
    >
      ✕
    </button>
  </div>
);
