import { describe, expect, it } from "vitest";

import { defaultBrickSize, heikinAshi, renko, type Bar } from "./transforms";

function bar(time: number, open: number, high: number, low: number, close: number): Bar {
  return { time, open, high, low, close };
}

/** A rising series with a plausible span around each close. */
function ramp(closes: number[]): Bar[] {
  return closes.map((close, index) => {
    const open = index === 0 ? close : closes[index - 1];
    return bar(index, open, Math.max(open, close) + 0.5, Math.min(open, close) - 0.5, close);
  });
}

describe("heikinAshi", () => {
  it("keeps one bar per input bar", () => {
    expect(heikinAshi(ramp([10, 11, 12])).length).toBe(3);
  });

  it("closes on the average of the bar's four prices", () => {
    const [first] = heikinAshi([bar(0, 10, 14, 8, 12)]);
    expect(first.close).toBeCloseTo((10 + 14 + 8 + 12) / 4);
  });

  it("opens on the midpoint of the previous bar's body", () => {
    const result = heikinAshi([bar(0, 10, 14, 8, 12), bar(1, 12, 16, 11, 15)]);
    expect(result[1].open).toBeCloseTo((result[0].open + result[0].close) / 2);
  });

  it("never lets a body escape its own wick", () => {
    // The derived open and close can fall outside the raw high-low span, and
    // a candle whose body sticks out past its wick renders as a glitch.
    const result = heikinAshi(ramp([100, 108, 96, 120, 90, 130]));
    result.forEach((entry) => {
      expect(entry.high).toBeGreaterThanOrEqual(Math.max(entry.open, entry.close));
      expect(entry.low).toBeLessThanOrEqual(Math.min(entry.open, entry.close));
    });
  });

  it("smooths a single-bar spike that raw candles show in full", () => {
    // The point of the style: one aberrant bar should not dominate.
    const raw = ramp([100, 100, 100, 140, 100, 100]);
    const smoothed = heikinAshi(raw);
    const rawJump = Math.abs(raw[3].close - raw[2].close);
    const smoothedJump = Math.abs(smoothed[3].close - smoothed[2].close);
    expect(smoothedJump).toBeLessThan(rawJump);
  });

  it("handles an empty series", () => {
    expect(heikinAshi([])).toEqual([]);
  });
});

describe("renko", () => {
  it("emits one brick per full move and nothing in between", () => {
    // Brick size 10, price walking 100 -> 130 in ten-point steps.
    const bricks = renko(ramp([100, 105, 110, 115, 120, 125, 130]), 10);
    expect(bricks.length).toBe(3);
    bricks.forEach((brick) => {
      expect(Math.abs(brick.close - brick.open)).toBeCloseTo(10);
    });
  });

  it("emits nothing while price stays inside one brick", () => {
    expect(renko(ramp([100, 103, 101, 104, 99, 102]), 10)).toEqual([]);
  });

  it("requires two bricks of movement to reverse", () => {
    // Up to 110 makes one up brick. Falling back to 101 is nearly a full
    // brick down, but a reversal needs two — so nothing more is emitted.
    const bricks = renko(ramp([100, 110, 101]), 10);
    expect(bricks.length).toBe(1);
    expect(bricks[0].close).toBeGreaterThan(bricks[0].open);
  });

  it("reverses once price has moved two bricks against the trend", () => {
    const bricks = renko(ramp([100, 110, 89]), 10);
    expect(bricks.length).toBe(2);
    // The reversing brick starts one size back from the anchor, so it runs
    // 100 -> 90 rather than 110 -> 100.
    const reversal = bricks[1];
    expect(reversal.open).toBeCloseTo(100);
    expect(reversal.close).toBeCloseTo(90);
  });

  it("does not emit a brick per bar when price oscillates on a boundary", () => {
    // The failure the two-brick reversal rule exists to prevent: without it
    // this produces a brick on nearly every bar.
    const oscillating = ramp(
      Array.from({ length: 60 }, (_, index) => (index % 2 === 0 ? 100 : 110)),
    );
    expect(renko(oscillating, 10).length).toBeLessThan(5);
  });

  it("gives every brick a strictly increasing time", () => {
    // Several bricks can complete on one bar, and the chart library silently
    // refuses a series whose times repeat.
    const bricks = renko(ramp([100, 100, 100, 200]), 10);
    expect(bricks.length).toBeGreaterThan(5);
    for (let index = 1; index < bricks.length; index += 1) {
      expect(bricks[index].time).toBeGreaterThan(bricks[index - 1].time);
    }
  });

  it("scales its default brick to the price level", () => {
    // A single size cannot serve a 300 stock and a 90,000 one.
    const cheap = ramp([300, 303, 306]);
    const dear = ramp([90_000, 90_900, 91_800]);
    expect(defaultBrickSize(cheap)).toBeCloseTo(3.03, 1);
    expect(defaultBrickSize(dear)).toBeGreaterThan(800);
  });

  it("falls back to a usable brick when prices are degenerate", () => {
    // A zero brick size would make the emit loop never advance.
    expect(defaultBrickSize([bar(0, 0, 0, 0, 0)])).toBeGreaterThan(0);
    expect(renko([bar(0, 0, 0, 0, 0)])).toEqual([]);
  });

  it("handles an empty series", () => {
    expect(renko([])).toEqual([]);
    expect(defaultBrickSize([])).toBeGreaterThan(0);
  });
});
