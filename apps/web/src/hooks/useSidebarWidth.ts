import { useCallback, useEffect, useRef, useState } from "react";

/**
 * The sidebar's width, draggable and remembered.
 *
 * The minimum is the width the sidebar had before it could be resized. Panels
 * inside it — the order ticket, the forecast table — were laid out against
 * that number, so allowing anything narrower would let a user drag the
 * interface into a broken state and have it stay broken across restarts.
 */
export const MIN_SIDEBAR_WIDTH = 400;

/**
 * The chart is the point of the screen. Past roughly half the viewport the
 * sidebar starts winning, so that is where the drag stops.
 */
const MAX_FRACTION = 0.55;

const STORAGE_KEY = "aureon.sidebar-width";

function maxWidth(): number {
  return Math.max(MIN_SIDEBAR_WIDTH, Math.round(window.innerWidth * MAX_FRACTION));
}

function clamp(width: number): number {
  return Math.min(Math.max(width, MIN_SIDEBAR_WIDTH), maxWidth());
}

function stored(): number {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return MIN_SIDEBAR_WIDTH;
    const parsed = Number(raw);
    // A corrupt or hand-edited value must not produce a zero-width sidebar
    // that cannot be dragged back, because the handle would be off screen.
    return Number.isFinite(parsed) ? clamp(parsed) : MIN_SIDEBAR_WIDTH;
  } catch {
    // Private browsing, or storage disabled. Not worth failing over.
    return MIN_SIDEBAR_WIDTH;
  }
}

export interface SidebarWidth {
  width: number;
  dragging: boolean;
  /** Attach to the drag handle. */
  onPointerDown: (event: React.PointerEvent) => void;
  /** Keyboard resizing, so the handle is not mouse-only. */
  onKeyDown: (event: React.KeyboardEvent) => void;
  reset: () => void;
}

export function useSidebarWidth(): SidebarWidth {
  const [width, setWidth] = useState<number>(() =>
    typeof window === "undefined" ? MIN_SIDEBAR_WIDTH : stored(),
  );
  const [dragging, setDragging] = useState(false);

  // Written on every drag frame but only read when the drag ends, so it is a
  // ref rather than state — re-rendering the whole workspace at pointer rate
  // to persist a number nobody is reading yet would make the drag stutter.
  const latest = useRef(width);
  latest.current = width;

  // Persisted from an effect rather than from the handlers. A write inside a
  // state updater would run twice under StrictMode, and writing from the
  // pointer handler would hit storage on every frame of a drag.
  useEffect(() => {
    if (dragging) return;
    try {
      window.localStorage.setItem(STORAGE_KEY, String(width));
    } catch {
      // Private browsing, or storage disabled. The width still works for
      // this session; there is nothing useful to tell the user.
    }
  }, [width, dragging]);

  // A window narrow enough to invalidate the stored width must not leave the
  // sidebar wider than the screen, which would push the chart out of view.
  useEffect(() => {
    const onResize = () => setWidth((current) => clamp(current));
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const onPointerDown = useCallback(
    (event: React.PointerEvent) => {
      event.preventDefault();
      setDragging(true);

      const startX = event.clientX;
      const startWidth = latest.current;

      // Captured on the handle so the drag survives the pointer moving over
      // the chart canvas, which otherwise swallows the events.
      const target = event.currentTarget as HTMLElement;
      target.setPointerCapture(event.pointerId);

      const onMove = (move: PointerEvent) => {
        // Dragging left widens: the handle is on the sidebar's left edge.
        setWidth(clamp(startWidth + (startX - move.clientX)));
      };

      const onUp = () => {
        // Clearing `dragging` is what commits the width to storage, via the
        // effect above.
        setDragging(false);
        target.releasePointerCapture(event.pointerId);
        target.removeEventListener("pointermove", onMove);
        target.removeEventListener("pointerup", onUp);
        target.removeEventListener("pointercancel", onUp);
      };

      target.addEventListener("pointermove", onMove);
      target.addEventListener("pointerup", onUp);
      target.addEventListener("pointercancel", onUp);
    },
    [],
  );

  const onKeyDown = useCallback(
    (event: React.KeyboardEvent) => {
      const step = event.shiftKey ? 64 : 16;
      let delta: number | null = null;

      if (event.key === "ArrowLeft") delta = step;
      else if (event.key === "ArrowRight") delta = -step;
      else if (event.key === "Home") delta = 0;
      else return;

      event.preventDefault();
      const home = event.key === "Home";

      // A functional update rather than `latest.current + step`. Held-down
      // arrow keys repeat faster than React re-renders, and reading the ref
      // would make every press in one frame compute the same result — so a
      // burst of five presses would move the edge one step, not five.
      setWidth((current) =>
        clamp(home ? MIN_SIDEBAR_WIDTH : current + (delta ?? 0)),
      );
    },
    [],
  );

  const reset = useCallback(() => setWidth(MIN_SIDEBAR_WIDTH), []);

  return { width, dragging, onPointerDown, onKeyDown, reset };
}
