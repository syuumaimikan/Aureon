/**
 * Drawings on a chart: trendlines, levels, fibonacci, notes.
 *
 * # Anchored to data, not to pixels
 *
 * Every point is stored as `{ time, price }`, never as a screen coordinate.
 * A trendline drawn across a week has to still touch the same two candles
 * after a zoom, a pan, or a window resize — a pixel-anchored line would slide
 * off the bars it was drawn against and quietly become a different claim
 * about the market.
 *
 * Conversion happens at paint time via the chart's own scales, which is also
 * why a drawing whose time is scrolled out of view simply fails to convert
 * and is skipped rather than clamped to the edge.
 */

export type DrawingKind =
  | "trendline"
  | "horizontal"
  | "vertical"
  | "ray"
  | "rectangle"
  | "fibonacci"
  | "label";

/** A point in chart space: a time on the axis and a price on the scale. */
export interface DrawingPoint {
  /** Seconds since the epoch, matching lightweight-charts' UTCTimestamp. */
  time: number;
  price: number;
}

export interface Drawing {
  id: string;
  kind: DrawingKind;
  /**
   * One point for a level or a note, two for anything with extent.
   *
   * A partially drawn shape is never stored — the second point is committed
   * on release, so a reload can never restore half a trendline.
   */
  points: DrawingPoint[];
  color: string;
  /** Free text, for `label` and as an optional annotation on the rest. */
  text?: string;
  createdAt: string;
}

/**
 * The retracement levels drawn between the two anchor points.
 *
 * 0 and 1 are included so the tool always shows the range it was drawn
 * across; without them the outermost line is 0.236 and the anchor points
 * themselves are invisible, which makes the tool hard to place accurately.
 */
export const FIB_LEVELS = [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1];

/** The palette offered in the toolbar. */
export const DRAWING_COLORS = [
  "#f0b90b",
  "#26a69a",
  "#ef5350",
  "#5b8def",
  "#b57edc",
  "#e0e6ed",
];

/** How many points a kind needs before it is complete. */
export function pointsRequired(kind: DrawingKind): 1 | 2 {
  switch (kind) {
    case "horizontal":
    case "vertical":
    case "label":
      return 1;
    default:
      return 2;
  }
}

const STORAGE_PREFIX = "aureon.drawings";

/**
 * Drawings are stored per symbol *and* timeframe.
 *
 * A trendline drawn on a daily chart is not a statement about the 5-minute
 * chart, and showing it there would be a claim the user never made.
 */
export function storageKey(symbol: string, timeframe: string): string {
  return `${STORAGE_PREFIX}.${symbol.toUpperCase()}.${timeframe}`;
}

export function loadDrawings(symbol: string, timeframe: string): Drawing[] {
  try {
    const raw = window.localStorage.getItem(storageKey(symbol, timeframe));
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    // Each entry is validated rather than trusted: a hand-edited or
    // half-written store must not put NaN into a coordinate conversion,
    // where it would silently paint nothing and look like a lost drawing.
    return parsed.filter(isDrawing);
  } catch {
    return [];
  }
}

export function saveDrawings(
  symbol: string,
  timeframe: string,
  drawings: Drawing[],
): void {
  try {
    if (drawings.length === 0) {
      window.localStorage.removeItem(storageKey(symbol, timeframe));
      return;
    }
    window.localStorage.setItem(
      storageKey(symbol, timeframe),
      JSON.stringify(drawings),
    );
  } catch {
    // Storage full or disabled. The drawings still work for this session,
    // and there is nothing useful to tell the user mid-drag.
  }
}

export function isDrawing(value: unknown): value is Drawing {
  if (typeof value !== "object" || value === null) return false;
  const candidate = value as Partial<Drawing>;

  if (typeof candidate.id !== "string") return false;
  if (typeof candidate.color !== "string") return false;
  if (!Array.isArray(candidate.points) || candidate.points.length === 0) {
    return false;
  }

  const kinds: DrawingKind[] = [
    "trendline",
    "horizontal",
    "vertical",
    "ray",
    "rectangle",
    "fibonacci",
    "label",
  ];
  if (!kinds.includes(candidate.kind as DrawingKind)) return false;

  if (candidate.points.length !== pointsRequired(candidate.kind as DrawingKind)) {
    return false;
  }

  return candidate.points.every(
    (point) =>
      typeof point?.time === "number" &&
      Number.isFinite(point.time) &&
      typeof point?.price === "number" &&
      Number.isFinite(point.price),
  );
}

/**
 * The fibonacci levels between two points, as `{ ratio, price }`.
 *
 * Measured from the *first* point to the second, so drawing bottom-to-top and
 * top-to-bottom give mirrored — not identical — results. That is the
 * behaviour a chartist expects: the direction of the drag says which end is
 * the origin of the move being retraced.
 */
export function fibonacciLevels(
  from: DrawingPoint,
  to: DrawingPoint,
): Array<{ ratio: number; price: number }> {
  const span = to.price - from.price;
  return FIB_LEVELS.map((ratio) => ({
    ratio,
    price: to.price - span * ratio,
  }));
}

/**
 * Extend a segment to `width` pixels, keeping its direction.
 *
 * Used for the ray tool. Returns the far end; the near end stays put.
 */
export function extendRay(
  from: { x: number; y: number },
  to: { x: number; y: number },
  width: number,
): { x: number; y: number } {
  const dx = to.x - from.x;
  const dy = to.y - from.y;

  // A zero-length drag has no direction to extend along. Returning the
  // original point draws nothing, which is right — the user has not yet said
  // which way the ray goes.
  if (dx === 0 && dy === 0) return to;

  // Scale so the far end lands beyond the pane on whichever axis runs out
  // first; the overlay clips the rest.
  const scale = (width * 2) / Math.hypot(dx, dy);
  return { x: from.x + dx * scale, y: from.y + dy * scale };
}

/** Distance from a point to a segment, for hit-testing a drawn line. */
export function distanceToSegment(
  point: { x: number; y: number },
  a: { x: number; y: number },
  b: { x: number; y: number },
): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const lengthSquared = dx * dx + dy * dy;

  if (lengthSquared === 0) return Math.hypot(point.x - a.x, point.y - a.y);

  // Projection of the point onto the segment, clamped to its ends so a click
  // far past a short line does not count as a hit on its infinite extension.
  const t = Math.max(
    0,
    Math.min(1, ((point.x - a.x) * dx + (point.y - a.y) * dy) / lengthSquared),
  );
  return Math.hypot(point.x - (a.x + t * dx), point.y - (a.y + t * dy));
}

/** How close a click must be, in pixels, to select a drawing. */
export const HIT_TOLERANCE = 6;

export function newId(): string {
  return `d-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}
