import { useEffect } from "react";

import type { Appearance } from "../services/account";

/**
 * Palettes for the direction colours.
 *
 * `red_up` is not a theme. In Japan, Korea and much of East Asia a rising
 * price is red and a falling one blue — the opposite of the Western
 * convention — so a red candle for a gain is a misread rather than a matter of
 * taste. `colorblind` swaps in blue and orange, which stay distinguishable
 * with red/green colour blindness.
 */
const PALETTES: Record<Appearance["price_colors"], { up: string; down: string }> = {
  green_up: { up: "#26a69a", down: "#ef5350" },
  red_up: { up: "#ef5350", down: "#2962ff" },
  colorblind: { up: "#2979ff", down: "#ff8f00" },
};

/** The light palette. Only the surfaces and text change; direction keeps its meaning. */
const LIGHT = {
  "--bg": "#f5f7fa",
  "--surface": "#ffffff",
  "--surface-raised": "#f0f3f8",
  "--border": "#dbe1ea",
  "--border-strong": "#c3ccda",
  "--text": "#0e1621",
  "--text-muted": "#5a6b80",
};

const DARK = {
  "--bg": "#070a0f",
  "--surface": "#0b1017",
  "--surface-raised": "#111825",
  "--border": "#1e2735",
  "--border-strong": "#2b3648",
  "--text": "#e6edf5",
  "--text-muted": "#8697ad",
};

/**
 * Apply an account's appearance to the document.
 *
 * Written as CSS custom properties on the root element rather than as a class
 * per option, so the stylesheet stays one palette deep and a new preference
 * does not multiply every rule.
 */
export function useAppearance(appearance: Appearance | null | undefined): void {
  useEffect(() => {
    const root = document.documentElement;
    if (!appearance) return;

    const prefersLight =
      appearance.theme === "light" ||
      (appearance.theme === "system" &&
        window.matchMedia?.("(prefers-color-scheme: light)").matches);

    const palette = prefersLight ? LIGHT : DARK;
    for (const [name, value] of Object.entries(palette)) {
      root.style.setProperty(name, value);
    }
    root.style.colorScheme = prefersLight ? "light" : "dark";

    const direction = PALETTES[appearance.price_colors] ?? PALETTES.green_up;
    root.style.setProperty("--up", direction.up);
    root.style.setProperty("--down", direction.down);
    root.style.setProperty("--accent", appearance.accent);

    root.style.setProperty("--font-size-base", `${appearance.font_size}px`);
    root.style.fontSize = `${appearance.font_size}px`;
    root.dataset.density = appearance.density;

    // A "system" theme has to keep following the system, not sample it once.
    if (appearance.theme !== "system" || !window.matchMedia) return;
    const query = window.matchMedia("(prefers-color-scheme: light)");
    const onChange = () => {
      const next = query.matches ? LIGHT : DARK;
      for (const [name, value] of Object.entries(next)) {
        root.style.setProperty(name, value);
      }
      root.style.colorScheme = query.matches ? "light" : "dark";
    };
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, [appearance]);
}

/** The chart's up/down colours for the current preference. */
export function chartColors(appearance: Appearance | null | undefined) {
  return PALETTES[appearance?.price_colors ?? "green_up"] ?? PALETTES.green_up;
}
