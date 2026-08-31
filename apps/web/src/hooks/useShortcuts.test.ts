import { describe, expect, it } from "vitest";

import { isTypingTarget } from "./useShortcuts";

/** A DOM-free stand-in with just the fields the guard reads. */
function element(
  tagName: string,
  options: { editable?: boolean; capturing?: boolean } = {},
): EventTarget {
  return {
    tagName,
    isContentEditable: options.editable ?? false,
    closest: (selector: string) =>
      options.capturing && selector === "[data-capture-keys]" ? {} : null,
  } as unknown as EventTarget;
}

describe("isTypingTarget", () => {
  it("claims every text-entry element", () => {
    // A bare `c` for "chart" firing while someone types a company name into
    // the search box is the failure this guard exists to prevent.
    for (const tag of ["INPUT", "TEXTAREA", "SELECT"]) {
      expect(isTypingTarget(element(tag))).toBe(true);
    }
  });

  it("claims a contenteditable region", () => {
    expect(isTypingTarget(element("DIV", { editable: true }))).toBe(true);
  });

  it("claims anything marked as capturing keys", () => {
    // The opt-out for a chart in a drawing mode, or any other widget that
    // wants the keyboard for the duration.
    expect(isTypingTarget(element("CANVAS", { capturing: true }))).toBe(true);
  });

  it("leaves ordinary elements alone", () => {
    expect(isTypingTarget(element("DIV"))).toBe(false);
    expect(isTypingTarget(element("BUTTON"))).toBe(false);
  });

  it("treats a missing target as not typing", () => {
    // Some synthetic events arrive with no target at all; throwing there
    // would break every shortcut rather than one.
    expect(isTypingTarget(null)).toBe(false);
  });
});
