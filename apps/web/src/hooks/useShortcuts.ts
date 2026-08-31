/**
 * Keyboard shortcuts.
 *
 * A trading interface is used by people who would rather not reach for the
 * mouse, so the bindings are single keys where they can be. That is only safe
 * because of the guard below.
 *
 * # The guard is the whole feature
 *
 * A bare `c` that switches to the chart is a disaster the moment someone is
 * typing a company name into a search box, a bot into an editor, or a note
 * onto a drawing. So a shortcut is ignored whenever the event came from a
 * text field, a `contenteditable` region, or anything the page has marked as
 * capturing keys — and whenever a modifier is held, because Ctrl+C is not
 * "chart".
 *
 * Ctrl+K is the exception: it is deliberately reachable *from* a text field,
 * because the palette is how you get out of one.
 */

import { useEffect } from "react";

export interface ShortcutHandlers {
  /** Ctrl+K / Cmd+K. Works even while typing. */
  onPalette?: () => void;
  /** `/` — focus the symbol search. */
  onSearch?: () => void;
  /** `c` */
  onChart?: () => void;
  /** `p` */
  onPortfolio?: () => void;
  /** `n` */
  onNews?: () => void;
  /** `t` */
  onTrade?: () => void;
  /** `b` */
  onBots?: () => void;
  /** `?` — show the shortcut list. */
  onHelp?: () => void;
}

/**
 * Whether a key event came from somewhere that owns the keyboard.
 *
 * Exported so the palette's own handling can reuse exactly this definition
 * rather than approximating it — two nearly-identical guards drifting apart
 * is how a shortcut ends up firing inside one particular input.
 */
export function isTypingTarget(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  if (!element) return false;
  if (/^(INPUT|TEXTAREA|SELECT)$/.test(element.tagName)) return true;
  if (element.isContentEditable) return true;
  // An opt-out for anything else that wants the keyboard — a chart in a
  // drawing mode, say.
  return element.closest("[data-capture-keys]") !== null;
}

export function useShortcuts(handlers: ShortcutHandlers): void {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const meta = event.metaKey || event.ctrlKey;

      // The palette first, and before the typing guard: it has to be
      // reachable from inside a text field, because it is how you leave one.
      if (meta && event.key.toLowerCase() === "k") {
        event.preventDefault();
        handlers.onPalette?.();
        return;
      }

      if (meta || event.altKey) return;
      if (isTypingTarget(event.target)) return;

      switch (event.key) {
        case "/":
          event.preventDefault();
          handlers.onSearch?.();
          break;
        case "?":
          event.preventDefault();
          handlers.onHelp?.();
          break;
        case "c":
        case "C":
          handlers.onChart?.();
          break;
        case "p":
        case "P":
          handlers.onPortfolio?.();
          break;
        case "n":
        case "N":
          handlers.onNews?.();
          break;
        case "t":
        case "T":
          handlers.onTrade?.();
          break;
        case "b":
        case "B":
          handlers.onBots?.();
          break;
        default:
          break;
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handlers]);
}
