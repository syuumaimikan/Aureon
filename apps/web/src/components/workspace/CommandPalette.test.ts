import { describe, expect, it } from "vitest";

import { fuzzyMatch, matchScore } from "./CommandPalette";

describe("fuzzyMatch", () => {
  it("matches a subsequence, which is what a palette trains people to expect", () => {
    // "opf" has to find "Open portfolio"; a substring match would not, and
    // typing three letters instead of the phrase is the entire point.
    expect(fuzzyMatch("Open portfolio", "opf")).toBe(true);
    expect(fuzzyMatch("Open portfolio", "port")).toBe(true);
  });

  it("requires the characters in order", () => {
    expect(fuzzyMatch("Open portfolio", "fpo")).toBe(false);
  });

  it("is case insensitive", () => {
    expect(fuzzyMatch("Open Portfolio", "OPEN")).toBe(true);
  });

  it("ignores spaces the user typed for readability", () => {
    expect(fuzzyMatch("Open portfolio", "op f")).toBe(true);
  });

  it("matches everything on an empty query", () => {
    expect(fuzzyMatch("anything", "")).toBe(true);
  });

  it("rejects a character the label does not contain", () => {
    expect(fuzzyMatch("Open portfolio", "opz")).toBe(false);
  });
});

describe("matchScore", () => {
  it("ranks a prefix above a word start above a mid-word hit", () => {
    // Without this ordering, "chart" can surface something that merely
    // contains c-h-a-r-t in order ahead of the command called "Chart".
    const prefix = matchScore("Chart style", "chart");
    const wordStart = matchScore("Open chart", "chart");
    // "Recharts" contains the query but not at any word boundary.
    const midWord = matchScore("Recharts panel", "chart");

    expect(prefix).toBeLessThan(wordStart);
    expect(wordStart).toBeLessThan(midWord);
  });

  it("ranks a mid-word hit above a merely scattered subsequence", () => {
    // Both are matches as far as `fuzzyMatch` is concerned; only the score
    // separates "contains the word" from "contains the letters".
    expect(matchScore("Backtest", "test")).toBeLessThan(
      matchScore("Backtest", "bkt"),
    );
  });

  it("scores everything equally on an empty query, preserving the given order", () => {
    expect(matchScore("Zebra", "")).toBe(matchScore("Apple", ""));
  });

  it("ignores spaces so a spaced query ranks like an unspaced one", () => {
    expect(matchScore("Chart", "ch art")).toBe(matchScore("Chart", "chart"));
  });
});
