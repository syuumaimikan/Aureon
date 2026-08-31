/**
 * Chart styles that rearrange the bars rather than just redrawing them.
 *
 * Heikin-Ashi and Renko are not alternative renderings of the same candles —
 * they are different candles. Both are computed here, on the client, because
 * both are purely presentational: nothing downstream trades off them, and a
 * user flipping between styles should not wait on a round trip.
 *
 * Both carry the same warning, and the UI states it: these smooth or discard
 * information. A Heikin-Ashi close is an average, not a price anything traded
 * at, and a Renko chart drops time entirely. Reading either as though it were
 * the raw tape is the mistake they invite.
 */

/** The shape both transforms consume and produce. */
export interface Bar {
  /** Seconds since the epoch, as lightweight-charts wants. */
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
}

/**
 * Heikin-Ashi bars.
 *
 * Each bar averages itself with the one before, which is what removes the
 * single-bar noise that makes a raw candlestick chart hard to read a trend
 * off. The cost is that the close is no longer a traded price and the open
 * no longer an opening one — the two are derived, and a stop placed off a
 * Heikin-Ashi low would sit somewhere the market never went.
 *
 * The first bar has nothing to average against, so it seeds from its own
 * open and close. Every implementation does this, and it means the first few
 * bars of a short window are not yet properly smoothed.
 */
export function heikinAshi(bars: Bar[]): Bar[] {
  const out: Bar[] = [];

  bars.forEach((bar, index) => {
    const close = (bar.open + bar.high + bar.low + bar.close) / 4;
    const previous = out[index - 1];
    const open = previous
      ? (previous.open + previous.close) / 2
      : (bar.open + bar.close) / 2;

    out.push({
      time: bar.time,
      open,
      close,
      // The extremes have to include the derived open and close, or a body
      // can stick out past its own wick.
      high: Math.max(bar.high, open, close),
      low: Math.min(bar.low, open, close),
    });
  });

  return out;
}

/**
 * Choose a Renko brick size from the data.
 *
 * A fixed absolute size cannot serve both a ¥300 stock and a $90,000 bitcoin,
 * so the default is proportional: a fraction of the median close. Median
 * rather than mean, because one outlier bar would otherwise set the scale for
 * the whole chart.
 */
export function defaultBrickSize(bars: Bar[]): number {
  if (bars.length === 0) return 1;

  const closes = bars.map((bar) => bar.close).sort((left, right) => left - right);
  const median = closes[Math.floor(closes.length / 2)];
  const size = Math.abs(median) * 0.01;

  // A zero or non-finite size would make the brick loop below never advance.
  return size > 0 && Number.isFinite(size) ? size : 1;
}

/**
 * Renko bricks.
 *
 * A brick is added only once price has moved a full `brickSize` from the last
 * one, so the x-axis stops being time: ten quiet days produce nothing, and one
 * violent hour produces twenty bricks. That is the point of the chart and also
 * its trap — the horizontal distance between two bricks means nothing.
 *
 * Reversing takes **two** bricks' worth of movement, not one. Without that
 * rule a series oscillating either side of a boundary emits a brick per bar
 * and the chart is noisier than the candles it replaced.
 *
 * Each brick is timestamped with the bar that completed it. Several bricks can
 * therefore share a timestamp; they are spread onto consecutive seconds so the
 * chart library, which requires strictly increasing times, can draw them.
 */
export function renko(bars: Bar[], brickSize?: number): Bar[] {
  if (bars.length === 0) return [];

  const size = brickSize && brickSize > 0 ? brickSize : defaultBrickSize(bars);
  const out: Bar[] = [];

  // The open of the brick currently being built, and which way the last
  // completed brick went.
  let anchor = bars[0].close;
  let direction: 1 | -1 | 0 = 0;

  bars.forEach((bar) => {
    // A brick needs one size to continue the trend, two to reverse it.
    let guard = 0;
    for (;;) {
      // Runaway guard. A gap of a thousand bricks is a data error, not a
      // chart, and emitting them all would hang the render.
      guard += 1;
      if (guard > 1_000) break;

      const upThreshold = anchor + (direction === -1 ? size * 2 : size);
      const downThreshold = anchor - (direction === 1 ? size * 2 : size);

      if (bar.close >= upThreshold) {
        // On a reversal the new brick starts one size away from the anchor,
        // not at it: the first size of the move retraces the previous brick.
        const open = direction === -1 ? anchor + size : anchor;
        const close = open + size;
        out.push({ time: bar.time, open, close, high: close, low: open });
        anchor = close;
        direction = 1;
        continue;
      }

      if (bar.close <= downThreshold) {
        const open = direction === 1 ? anchor - size : anchor;
        const close = open - size;
        out.push({ time: bar.time, open, close, high: open, low: close });
        anchor = close;
        direction = -1;
        continue;
      }

      break;
    }
  });

  return spreadTimes(out);
}

/**
 * Push duplicate timestamps onto consecutive seconds.
 *
 * lightweight-charts silently refuses a series whose times are not strictly
 * increasing, and several Renko bricks completing on one bar is normal rather
 * than exceptional. The shift is one second per brick, far below the
 * resolution of any timeframe the chart draws.
 */
function spreadTimes(bars: Bar[]): Bar[] {
  let previous = -Infinity;
  return bars.map((bar) => {
    const time = bar.time > previous ? bar.time : previous + 1;
    previous = time;
    return { ...bar, time };
  });
}
