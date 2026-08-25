import React, { useCallback, useEffect, useRef, useState } from "react";
import type { IChartApi, ISeriesApi, Time } from "lightweight-charts";

import {
  distanceToSegment,
  extendRay,
  fibonacciLevels,
  HIT_TOLERANCE,
  newId,
  pointsRequired,
  type Drawing,
  type DrawingKind,
  type DrawingPoint,
} from "./drawings";

interface Props {
  chart: IChartApi | null;
  /**
   * Any price series. Only `priceToCoordinate` and `coordinateToPrice` are
   * used, which every series type provides — so a line chart carries drawings
   * exactly as a candlestick one does.
   */
  series: ISeriesApi<
    "Candlestick" | "Bar" | "Line" | "Area" | "Baseline"
  > | null;
  drawings: Drawing[];
  /** `null` means the pointer pans the chart instead of drawing. */
  tool: DrawingKind | null;
  color: string;
  selectedId: string | null;
  locale: string;
  /**
   * Changes whenever the chart's data is replaced.
   *
   * Repainting only on visible-range changes is not enough: swapping the
   * timeframe replaces the series without necessarily moving the range, and
   * the paint that follows the drawings loading can land before the new
   * candles are in. Coordinate conversion then fails for every point and the
   * drawings silently vanish until something else nudges the chart.
   */
  revision: number;
  onCommit: (drawing: Drawing) => void;
  onSelect: (id: string | null) => void;
}

/**
 * The canvas that paints drawings over the chart.
 *
 * # Why a canvas rather than chart primitives
 *
 * lightweight-charts has no drawing tools, and expressing a trendline as a
 * two-point line series would put it on the price scale — it would be
 * included in autoscaling and would appear in the legend as if it were data.
 * A drawing is an annotation, not a series, and painting it separately keeps
 * that distinction true.
 *
 * The canvas is repainted from the chart's own scales on every visible-range
 * change, so drawings track pan and zoom exactly rather than approximately.
 */
export const ChartDrawings: React.FC<Props> = ({
  chart,
  series,
  drawings,
  tool,
  color,
  selectedId,
  locale,
  revision,
  onCommit,
  onSelect,
}) => {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  // The in-progress shape. State rather than a ref because it has to repaint
  // on every pointer move, which is exactly what a re-render does.
  const [draft, setDraft] = useState<Drawing | null>(null);
  const draftRef = useRef<Drawing | null>(null);
  draftRef.current = draft;

  /** Chart space → screen space. `null` when the point is not on screen. */
  const toScreen = useCallback(
    (point: DrawingPoint): { x: number; y: number } | null => {
      if (!chart || !series) return null;
      const x = chart.timeScale().timeToCoordinate(point.time as Time);
      const y = series.priceToCoordinate(point.price);
      // Scrolled out of view. Skipped rather than clamped to the edge, where
      // it would draw a line the user never placed.
      if (x === null || y === null) return null;
      return { x, y };
    },
    [chart, series],
  );

  /** Screen space → chart space. */
  const toChart = useCallback(
    (x: number, y: number): DrawingPoint | null => {
      if (!chart || !series) return null;
      const time = chart.timeScale().coordinateToTime(x);
      const price = series.coordinateToPrice(y);
      if (time === null || price === null) return null;
      return { time: time as number, price };
    },
    [chart, series],
  );

  const paint = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const context = canvas.getContext("2d");
    if (!context) return;

    const ratio = window.devicePixelRatio || 1;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;

    // Resized here rather than in a layout effect: the chart's own resize
    // observer fires first, and matching it in the same frame avoids a
    // one-frame flash of stale drawings at the old size.
    if (canvas.width !== width * ratio || canvas.height !== height * ratio) {
      canvas.width = width * ratio;
      canvas.height = height * ratio;
    }
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.clearRect(0, 0, width, height);

    const all = draft ? [...drawings, draft] : drawings;
    for (const drawing of all) {
      paintOne(context, drawing, width, height, drawing.id === selectedId, locale, toScreen);
    }
  }, [drawings, draft, selectedId, locale, toScreen, revision]);

  // Repaint whenever the chart moves. `subscribeVisibleLogicalRangeChange`
  // fires on pan, zoom and resize, which is every way a drawing's screen
  // position can change without its data changing.
  useEffect(() => {
    if (!chart) return;
    const handler = () => paint();
    chart.timeScale().subscribeVisibleLogicalRangeChange(handler);
    paint();
    return () => {
      chart.timeScale().unsubscribeVisibleLogicalRangeChange(handler);
    };
  }, [chart, paint]);

  useEffect(() => {
    paint();
  }, [paint]);

  const onPointerDown = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;

    if (!tool) {
      // No tool: the canvas is a hit-tester for selection only, and anything
      // that is not a hit falls through to the chart for panning.
      onSelect(hitTest({ x, y }, drawings, toScreen));
      return;
    }

    const point = toChart(x, y);
    if (!point) return;

    const started: Drawing = {
      id: newId(),
      kind: tool,
      points: pointsRequired(tool) === 1 ? [point] : [point, point],
      color,
      createdAt: new Date().toISOString(),
    };

    if (pointsRequired(tool) === 1) {
      // A level or a note is complete the moment it is placed; there is no
      // second point to drag out, so nothing needs capturing.
      onCommit(started);
      return;
    }

    // Captured only for the drag, so the pointer leaving the canvas mid-drag
    // does not strand a half-drawn shape.
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Not an active pointer. The drag still works; it just will not
      // survive the cursor leaving the pane.
    }
    setDraft(started);
  };

  const onPointerMove = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const current = draftRef.current;
    if (!current) return;

    const rect = event.currentTarget.getBoundingClientRect();
    const point = toChart(event.clientX - rect.left, event.clientY - rect.top);
    if (!point) return;

    setDraft({ ...current, points: [current.points[0], point] });
  };

  const onPointerUp = (event: React.PointerEvent<HTMLCanvasElement>) => {
    const current = draftRef.current;
    setDraft(null);
    if (!current) return;

    try {
      event.currentTarget.releasePointerCapture(event.pointerId);
    } catch {
      // Never captured, or already released.
    }

    // A click without a drag is not a shape. Discarded rather than stored as
    // a zero-length line, which would be invisible but still selectable and
    // would accumulate silently.
    const [from, to] = current.points;
    const a = toScreen(from);
    const b = toScreen(to);
    if (a && b && Math.hypot(b.x - a.x, b.y - a.y) < 4) return;

    onCommit(current);
  };

  return (
    <canvas
      ref={canvasRef}
      className="chart-drawings"
      // Only captures the pointer while a tool is active; otherwise clicks
      // pass through so the chart still pans and the crosshair still works.
      style={{ pointerEvents: tool ? "auto" : "none", cursor: tool ? "crosshair" : "default" }}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
    />
  );
};

/** Which drawing, if any, is under the pointer. */
function hitTest(
  point: { x: number; y: number },
  drawings: Drawing[],
  toScreen: (point: DrawingPoint) => { x: number; y: number } | null,
): string | null {
  // Reversed, so the most recently drawn shape wins when several overlap —
  // that is the one the user is most likely reaching for.
  for (const drawing of [...drawings].reverse()) {
    const points = drawing.points.map(toScreen);
    if (points.some((entry) => entry === null)) continue;
    const [a, b] = points as Array<{ x: number; y: number }>;

    if (drawing.kind === "horizontal") {
      if (Math.abs(point.y - a.y) <= HIT_TOLERANCE) return drawing.id;
    } else if (drawing.kind === "vertical") {
      if (Math.abs(point.x - a.x) <= HIT_TOLERANCE) return drawing.id;
    } else if (drawing.kind === "label") {
      if (Math.hypot(point.x - a.x, point.y - a.y) <= HIT_TOLERANCE * 2) {
        return drawing.id;
      }
    } else if (b && distanceToSegment(point, a, b) <= HIT_TOLERANCE) {
      return drawing.id;
    }
  }
  return null;
}

function paintOne(
  context: CanvasRenderingContext2D,
  drawing: Drawing,
  width: number,
  height: number,
  selected: boolean,
  locale: string,
  toScreen: (point: DrawingPoint) => { x: number; y: number } | null,
): void {
  const screen = drawing.points.map(toScreen);
  if (screen.some((entry) => entry === null)) return;
  const [a, b] = screen as Array<{ x: number; y: number }>;

  context.save();
  context.strokeStyle = drawing.color;
  context.fillStyle = drawing.color;
  context.lineWidth = selected ? 2 : 1.5;
  context.font = "11px ui-monospace, monospace";

  switch (drawing.kind) {
    case "horizontal":
      context.beginPath();
      context.moveTo(0, a.y);
      context.lineTo(width, a.y);
      context.stroke();
      label(context, drawing.points[0].price.toLocaleString(locale), 4, a.y - 4);
      break;

    case "vertical":
      context.beginPath();
      context.moveTo(a.x, 0);
      context.lineTo(a.x, height);
      context.stroke();
      break;

    case "trendline":
      context.beginPath();
      context.moveTo(a.x, a.y);
      context.lineTo(b.x, b.y);
      context.stroke();
      break;

    case "ray": {
      const far = extendRay(a, b, width);
      context.beginPath();
      context.moveTo(a.x, a.y);
      context.lineTo(far.x, far.y);
      context.stroke();
      break;
    }

    case "rectangle":
      context.globalAlpha = 0.12;
      context.fillRect(a.x, a.y, b.x - a.x, b.y - a.y);
      context.globalAlpha = 1;
      context.strokeRect(a.x, a.y, b.x - a.x, b.y - a.y);
      break;

    case "fibonacci": {
      const levels = fibonacciLevels(drawing.points[0], drawing.points[1]);
      const left = Math.min(a.x, b.x);
      const right = Math.max(a.x, b.x);

      for (const level of levels) {
        const y = toScreen({ time: drawing.points[0].time, price: level.price });
        if (!y) continue;
        // The 0 and 1 lines are the anchors rather than retracements, so they
        // are drawn solid while the levels between them are dashed. Without
        // the distinction the tool looks like seven equally meaningful lines.
        context.setLineDash(level.ratio === 0 || level.ratio === 1 ? [] : [4, 4]);
        context.beginPath();
        context.moveTo(left, y.y);
        context.lineTo(right, y.y);
        context.stroke();
        label(
          context,
          `${(level.ratio * 100).toFixed(1)}%  ${level.price.toLocaleString(locale, {
            maximumFractionDigits: 2,
          })}`,
          right + 4,
          y.y - 3,
        );
      }
      context.setLineDash([]);
      break;
    }

    case "label":
      context.beginPath();
      context.arc(a.x, a.y, 4, 0, Math.PI * 2);
      context.fill();
      if (drawing.text) label(context, drawing.text, a.x + 8, a.y - 6);
      break;
  }

  // Handles on the selected shape's anchors, so it is obvious which one a
  // delete would remove.
  if (selected) {
    for (const point of screen as Array<{ x: number; y: number }>) {
      context.beginPath();
      context.arc(point.x, point.y, 4, 0, Math.PI * 2);
      context.fillStyle = "#0b1017";
      context.fill();
      context.stroke();
    }
  }

  context.restore();
}

/** Text with a dark plate behind it, so it stays readable over candles. */
function label(
  context: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
): void {
  const metrics = context.measureText(text);
  const previous = context.fillStyle;
  context.fillStyle = "rgba(11, 16, 23, 0.75)";
  context.fillRect(x - 2, y - 10, metrics.width + 4, 13);
  context.fillStyle = previous;
  context.fillText(text, x, y);
}
