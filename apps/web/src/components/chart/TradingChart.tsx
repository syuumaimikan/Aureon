import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  AreaSeries,
  BarSeries,
  BaselineSeries,
  CandlestickSeries,
  createChart,
  createSeriesMarkers,
  HistogramSeries,
  LineSeries,
  type IChartApi,
  type ISeriesApi,
  type ISeriesMarkersPluginApi,
  type SeriesMarker,
  type Time,
  type UTCTimestamp,
} from "lightweight-charts";

import type { Candle, ChartForecast } from "../../services/trading";
import { ChartDrawings } from "./ChartDrawings";
import { DrawingToolbar, type DrawingToolbarLabels } from "./DrawingToolbar";
import { heikinAshi, renko, type Bar } from "./transforms";
import {
  colorFor,
  groupByPane,
  type IndicatorResponse,
} from "../../services/indicators";
import {
  loadDrawings,
  saveDrawings,
  type Drawing,
  type DrawingKind,
} from "./drawings";

/**
 * A TradingView-style price chart with the AI's projection drawn as a
 * continuation of the live candles.
 *
 * The forecast is rendered in layers so a beginner can read it at a glance
 * without understanding percentiles:
 *
 * 1. A wide, pale band from the 5th to the 95th percentile — "realistically,
 *    it ends up somewhere in here".
 * 2. A narrower, stronger band from the 25th to the 75th — "and more likely
 *    in here". Two tones rather than one is the difference between a cone
 *    that says "somewhere in this range" and one that says where inside it.
 * 3. A dashed median line — "this is the single most likely path".
 * 4. Three faint scenario paths — how it actually gets there if things go
 *    well, as expected, or badly. A cone says where it might end up; the
 *    paths say what the route looks like, which is the part a percentile
 *    band cannot express.
 * 5. Hollow projected candles — visually distinct from the solid real ones so
 *    the future is never mistaken for the past.
 *
 * # How the bands are drawn
 *
 * The library has no range series, so a band is faked with stacked area
 * series: an area fills from its line down to the bottom of the pane, and
 * painting a background-coloured area over it cuts the lower part away.
 *
 * With two bands the order matters and is not obvious. Painting the inner
 * band's cutout naively would erase the outer band's lower half. So the four
 * areas go on as: outer-upper (pale), inner-upper (strong), inner-lower
 * (pale again, restoring the outer tone), outer-lower (background). Each one
 * repaints only from its own line downward, and the result is a two-tone cone.
 */

export interface TradingChartProps {
  candles: Candle[];
  forecast: ChartForecast | null;
  showForecast: boolean;
  showVolume: boolean;
  height?: number;
  /** Locale for axis labels and tooltips. */
  locale: string;
  onCrosshairMove?: (price: number | null) => void;
  /**
   * Drawings are stored against this pair. A trendline drawn on a daily
   * chart is not a statement about the 5-minute chart.
   */
  symbol?: string;
  timeframe?: string;
  drawingLabels?: DrawingToolbarLabels;
  /** How the price series is drawn. Candles unless the user chose otherwise. */
  chartStyle?: ChartStyle;
  /**
   * Fills to mark on the chart, already filtered to this instrument.
   *
   * Marked rather than left to memory: the question a chart is being asked
   * after a trade is "where did I get in, and where am I now" — and answering
   * it from the order list means reading a timestamp and finding it by eye.
   */
  trades?: ChartTrade[];
  /** The current price, so a marker can carry the position's P&L. */
  markPrice?: number | null;
  /**
   * Indicator series to draw, already computed by the backend.
   *
   * Overlays share the price scale; each oscillator group gets its own pane.
   * Passing `null` draws none, which is also what happens while a fetch for a
   * newly-selected indicator is still in flight — a half-drawn set would be
   * worse than an empty one.
   */
  indicators?: IndicatorResponse | null;
}

/** One fill worth marking. */
export interface ChartTrade {
  time: number;
  side: "buy" | "sell";
  price: number;
  quantity: number;
  /** Realised P&L on a closing fill; absent on an opening one. */
  realizedPnl?: number | null;
}

/**
 * The price-series shapes the chart can draw.
 *
 * Mirrors `aureon_account::ChartStyle`. The two are kept in step by the API
 * contract rather than by a shared type, so this list is the client's own
 * statement of what it can render — a style the server knows and this does
 * not falls back to candles rather than drawing nothing.
 */
export type ChartStyle =
  | "candles"
  | "bars"
  | "hollow_candles"
  | "heikin_ashi"
  | "renko"
  | "line"
  | "area"
  | "baseline";

/** Whether a style carries a high and a low, or only a close. */
export function stylesShowsOhlc(style: ChartStyle): boolean {
  return (
    style === "candles" ||
    style === "bars" ||
    style === "hollow_candles" ||
    style === "heikin_ashi" ||
    style === "renko"
  );
}

/**
 * Styles that rearrange the bars rather than redrawing them.
 *
 * Volume, forecasts and trade markers are all indexed by the *original* bar
 * times. Renko discards that axis, so anything keyed to it would land on the
 * wrong brick — hence the checks against this rather than against each style
 * by name.
 */
export function styleRewritesTimeAxis(style: ChartStyle): boolean {
  return style === "renko";
}

const COLORS = {
  background: "#0b1017",
  grid: "#161d29",
  text: "#8697ad",
  border: "#1e2735",
  up: "#26a69a",
  down: "#ef5350",
  volumeUp: "rgba(38, 166, 154, 0.35)",
  volumeDown: "rgba(239, 83, 80, 0.35)",
  forecastLine: "#f0b90b",
  /// The 5th-95th range: wide and pale.
  forecastBandOuter: "rgba(240, 185, 11, 0.12)",
  /// The 25th-75th range: narrower and stronger, so the eye lands on it.
  forecastBandInner: "rgba(240, 185, 11, 0.28)",
  /// The three scenario routes. Faint enough that the median stays the
  /// headline, distinct enough to trace one with the eye.
  scenarioBullish: "rgba(38, 166, 154, 0.5)",
  scenarioBase: "rgba(240, 185, 11, 0.35)",
  scenarioBearish: "rgba(239, 83, 80, 0.5)",
  forecastUp: "rgba(38, 166, 154, 0.55)",
  forecastDown: "rgba(239, 83, 80, 0.55)",
};

/**
 * Where the readout sits relative to the pointer.
 *
 * Above and to the right by default, because that is the corner a cursor
 * least often covers. Flips on either axis when it would otherwise be clipped
 * by the chart's own bounds — a tooltip half outside the pane is worse than
 * one on the other side of the cursor.
 *
 * Exported and pure so the arithmetic can be checked without a chart.
 */
export function tooltipPosition(
  pointer: { x: number; y: number },
  size: { width: number; height: number },
  container: { width: number; height: number },
  offset = 14,
): { left: number; top: number } {
  const spillsRight = pointer.x + offset + size.width > container.width;
  const spillsTop = pointer.y - offset - size.height < 0;

  return {
    left: spillsRight
      ? Math.max(0, pointer.x - offset - size.width)
      : pointer.x + offset,
    top: spillsTop
      ? Math.min(container.height - size.height, pointer.y + offset)
      : pointer.y - offset - size.height,
  };
}

function toSeconds(timestamp: string): UTCTimestamp {
  return Math.floor(new Date(timestamp).getTime() / 1000) as UTCTimestamp;
}

/**
 * Deduplicate and sort by time.
 *
 * lightweight-charts throws if `setData` receives out-of-order or duplicate
 * timestamps, and intraday feeds do occasionally repeat a bar.
 */
function normalize<T extends { time: Time }>(points: T[]): T[] {
  const byTime = new Map<number, T>();
  points.forEach((point) => byTime.set(point.time as number, point));
  return Array.from(byTime.values()).sort(
    (left, right) => (left.time as number) - (right.time as number),
  );
}

export const TradingChart: React.FC<TradingChartProps> = ({
  candles,
  forecast,
  showForecast,
  showVolume,
  height = 460,
  locale,
  onCrosshairMove,
  symbol,
  timeframe,
  drawingLabels,
  chartStyle = "candles",
  trades,
  markPrice,
  indicators,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<IChartApi | null>(null);
  // Widened, because the series type now depends on the chosen style. The
  // drawings overlay only needs `priceToCoordinate`, which every series has.
  const priceSeriesRef = useRef<ISeriesApi<
    "Candlestick" | "Bar" | "Line" | "Area" | "Baseline"
  > | null>(null);
  const volumeSeriesRef = useRef<ISeriesApi<"Histogram"> | null>(null);
  const forecastCandlesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const medianRef = useRef<ISeriesApi<"Line"> | null>(null);
  const outerUpperRef = useRef<ISeriesApi<"Area"> | null>(null);
  const innerUpperRef = useRef<ISeriesApi<"Area"> | null>(null);
  const innerLowerRef = useRef<ISeriesApi<"Area"> | null>(null);
  const outerLowerRef = useRef<ISeriesApi<"Area"> | null>(null);
  const scenarioRefs = useRef<Record<string, ISeriesApi<"Line">>>({});
  const hasFittedRef = useRef(false);
  const markersRef = useRef<ISeriesMarkersPluginApi<Time> | null>(null);
  // Indicator series, torn down and rebuilt whenever the selection changes.
  // Held in a ref rather than state because they are chart objects, not
  // renderable values, and writing them through state would re-render the
  // component on every fetch for no visual difference.
  const indicatorSeriesRef = useRef<ISeriesApi<"Line" | "Histogram">[]>([]);

  // The readout that follows the cursor. Held in a ref and written directly
  // rather than through state: the crosshair fires on every mouse move, and a
  // re-render per pixel would make the chart stutter.
  const tooltipRef = useRef<HTMLDivElement>(null);

  // Drawings, and which tool is placing them. `chartReady` exists only to
  // re-render once the chart object is available -- the overlay needs it to
  // convert coordinates, and a ref alone would not trigger that render.
  const [chartReady, setChartReady] = useState(false);
  const [tool, setTool] = useState<DrawingKind | null>(null);
  const [drawingColor, setDrawingColor] = useState("#f0b90b");
  const [drawings, setDrawings] = useState<Drawing[]>([]);
  const [selectedDrawing, setSelectedDrawing] = useState<string | null>(null);

  const drawingScope = symbol && timeframe ? { symbol, timeframe } : null;

  // Bumped whenever the candles are replaced, so the overlay repaints against
  // the new series rather than against coordinates that no longer resolve.
  const dataRevision =
    candles.length === 0
      ? 0
      : candles.length +
        Date.parse(candles[candles.length - 1].timestamp);

  // Reloaded whenever the pair changes, so switching symbols swaps the
  // drawings rather than carrying one chart's annotations onto another's.
  useEffect(() => {
    if (!drawingScope) {
      setDrawings([]);
      return;
    }
    setDrawings(loadDrawings(drawingScope.symbol, drawingScope.timeframe));
    setSelectedDrawing(null);
  }, [drawingScope?.symbol, drawingScope?.timeframe]);

  const persist = useCallback(
    (next: Drawing[]) => {
      setDrawings(next);
      if (drawingScope) {
        saveDrawings(drawingScope.symbol, drawingScope.timeframe, next);
      }
    },
    [drawingScope?.symbol, drawingScope?.timeframe],
  );

  // Delete removes the selected drawing. Bound on the window rather than the
  // canvas because the canvas only takes focus while a tool is active, and a
  // user who has just clicked a line expects Delete to work.
  useEffect(() => {
    if (!selectedDrawing) return;
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      // Not while typing: Delete in a text field means something else.
      if (target && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;

      if (event.key === "Delete" || event.key === "Backspace") {
        event.preventDefault();
        persist(drawings.filter((entry) => entry.id !== selectedDrawing));
        setSelectedDrawing(null);
      } else if (event.key === "Escape") {
        setSelectedDrawing(null);
        setTool(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selectedDrawing, drawings, persist]);

  // Chart creation is deliberately separate from data updates: recreating the
  // chart on every data refresh would reset the user's pan and zoom.
  useEffect(() => {
    if (!containerRef.current) {
      return;
    }

    const chart = createChart(containerRef.current, {
      layout: {
        background: { color: COLORS.background },
        textColor: COLORS.text,
        attributionLogo: false,
      },
      grid: {
        vertLines: { color: COLORS.grid },
        horzLines: { color: COLORS.grid },
      },
      rightPriceScale: { borderColor: COLORS.border },
      timeScale: {
        borderColor: COLORS.border,
        timeVisible: true,
        secondsVisible: false,
        // Leave room on the right so the projection is not jammed against
        // the edge the moment it renders.
        rightOffset: 12,
      },
      crosshair: { mode: 0 },
      localization: { locale },
      autoSize: true,
    });

    chartRef.current = chart;
    setChartReady(true);

    // One series, chosen by style. Recreating the chart on a style change
    // costs the user's pan and zoom, which is acceptable for a deliberate,
    // rare action and much safer than swapping a series in place while five
    // other series and an overlay hold references to it.
    switch (chartStyle) {
      case "bars":
        priceSeriesRef.current = chart.addSeries(BarSeries, {
          upColor: COLORS.up,
          downColor: COLORS.down,
          thinBars: false,
        });
        break;
      case "hollow_candles":
        priceSeriesRef.current = chart.addSeries(CandlestickSeries, {
          // Hollow means the body is the background colour and the border
          // carries the direction, which is what keeps a dense chart legible.
          upColor: "transparent",
          downColor: "transparent",
          borderUpColor: COLORS.up,
          borderDownColor: COLORS.down,
          wickUpColor: COLORS.up,
          wickDownColor: COLORS.down,
        });
        break;
      case "line":
        priceSeriesRef.current = chart.addSeries(LineSeries, {
          color: COLORS.up,
          lineWidth: 2,
        });
        break;
      case "area":
        priceSeriesRef.current = chart.addSeries(AreaSeries, {
          lineColor: COLORS.up,
          topColor: "rgba(38, 166, 154, 0.35)",
          bottomColor: "rgba(38, 166, 154, 0.02)",
          lineWidth: 2,
        });
        break;
      case "baseline":
        priceSeriesRef.current = chart.addSeries(BaselineSeries, {
          topLineColor: COLORS.up,
          topFillColor1: "rgba(38, 166, 154, 0.28)",
          topFillColor2: "rgba(38, 166, 154, 0.02)",
          bottomLineColor: COLORS.down,
          bottomFillColor1: "rgba(239, 83, 80, 0.02)",
          bottomFillColor2: "rgba(239, 83, 80, 0.28)",
          lineWidth: 2,
        });
        break;
      default:
        priceSeriesRef.current = chart.addSeries(CandlestickSeries, {
          upColor: COLORS.up,
          downColor: COLORS.down,
          borderUpColor: COLORS.up,
          borderDownColor: COLORS.down,
          wickUpColor: COLORS.up,
          wickDownColor: COLORS.down,
        });
    }

    volumeSeriesRef.current = chart.addSeries(HistogramSeries, {
      priceFormat: { type: "volume" },
      priceScaleId: "volume",
    });
    // Pin volume to the bottom fifth so it never fights the price series.
    chart.priceScale("volume").applyOptions({
      scaleMargins: { top: 0.82, bottom: 0 },
    });

    // Order is load-bearing — see the module comment. Each area paints from
    // its own line down, so a later one repaints what an earlier one covered.
    const band = (fill: string) =>
      chart.addSeries(AreaSeries, {
        lineColor: "rgba(0,0,0,0)",
        topColor: fill,
        bottomColor: fill,
        lineWidth: 1,
        priceLineVisible: false,
        lastValueVisible: false,
        crosshairMarkerVisible: false,
      });

    outerUpperRef.current = band(COLORS.forecastBandOuter);
    innerUpperRef.current = band(COLORS.forecastBandInner);
    innerLowerRef.current = band(COLORS.forecastBandOuter);
    outerLowerRef.current = band(COLORS.background);

    forecastCandlesRef.current = chart.addSeries(CandlestickSeries, {
      upColor: "rgba(0,0,0,0)",
      downColor: "rgba(0,0,0,0)",
      borderUpColor: COLORS.forecastUp,
      borderDownColor: COLORS.forecastDown,
      wickUpColor: COLORS.forecastUp,
      wickDownColor: COLORS.forecastDown,
      priceLineVisible: false,
      lastValueVisible: false,
    });

    // Drawn before the median so the median stays on top of them.
    scenarioRefs.current = {
      bullish: chart.addSeries(LineSeries, {
        color: COLORS.scenarioBullish,
        lineWidth: 1,
        priceLineVisible: false,
        lastValueVisible: false,
        crosshairMarkerVisible: false,
      }),
      base: chart.addSeries(LineSeries, {
        color: COLORS.scenarioBase,
        lineWidth: 1,
        priceLineVisible: false,
        lastValueVisible: false,
        crosshairMarkerVisible: false,
      }),
      bearish: chart.addSeries(LineSeries, {
        color: COLORS.scenarioBearish,
        lineWidth: 1,
        priceLineVisible: false,
        lastValueVisible: false,
        crosshairMarkerVisible: false,
      }),
    };

    medianRef.current = chart.addSeries(LineSeries, {
      color: COLORS.forecastLine,
      lineWidth: 2,
      lineStyle: 2,
      priceLineVisible: false,
      lastValueVisible: true,
      crosshairMarkerVisible: true,
    });

    chart.subscribeCrosshairMove((param) => {
      const priceSeries = priceSeriesRef.current;
      const tooltip = tooltipRef.current;
      const container = containerRef.current;

      // Off the chart, or between bars: hide rather than freeze on a stale
      // number, which would read as the price under the cursor and is not.
      if (!priceSeries || !param.time || !param.point || !container) {
        onCrosshairMove?.(null);
        if (tooltip) tooltip.style.display = "none";
        return;
      }

      const bar = param.seriesData.get(priceSeries) as
        | { open?: number; high?: number; low?: number; close?: number }
        | undefined;
      onCrosshairMove?.(bar?.close ?? null);

      if (!tooltip) return;

      // The price at the cursor's own height, not the bar's close: the user
      // is pointing at a level on the axis, and that is what they are asking.
      const atCursor = priceSeries.coordinateToPrice(param.point.y);
      if (atCursor == null) {
        tooltip.style.display = "none";
        return;
      }

      const format = (value: number | undefined) =>
        value == null
          ? "—"
          : value.toLocaleString(locale, { maximumFractionDigits: 2 });

      tooltip.innerHTML =
        `<span class="chart-tooltip__price">${format(atCursor as number)}</span>` +
        (bar?.close != null
          ? `<span class="chart-tooltip__ohlc">O ${format(bar.open)} H ${format(
              bar.high,
            )} L ${format(bar.low)} C ${format(bar.close)}</span>`
          : "");

      tooltip.style.display = "block";

      const { left, top } = tooltipPosition(
        param.point,
        { width: tooltip.offsetWidth, height: tooltip.offsetHeight },
        { width: container.clientWidth, height: container.clientHeight },
      );
      tooltip.style.left = `${left}px`;
      tooltip.style.top = `${top}px`;
    });

    return () => {
      chart.remove();
      chartRef.current = null;
      setChartReady(false);
      priceSeriesRef.current = null;
      // Owned by the series, so it goes when the chart does. Cleared here so
      // the next chart creates its own rather than writing into a dead one.
      markersRef.current = null;
      volumeSeriesRef.current = null;
      forecastCandlesRef.current = null;
      medianRef.current = null;
      outerUpperRef.current = null;
      innerUpperRef.current = null;
      innerLowerRef.current = null;
      outerLowerRef.current = null;
      scenarioRefs.current = {};
      // Owned by the chart that was just removed; the next effect run must
      // build its own rather than removing series from a dead chart.
      indicatorSeriesRef.current = [];
      hasFittedRef.current = false;
    };
    // `onCrosshairMove` is intentionally excluded: a new callback identity on
    // every render would tear down and rebuild the whole chart.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [locale, chartStyle]);

  useEffect(() => {
    const priceSeries = priceSeriesRef.current;
    const volumeSeries = volumeSeriesRef.current;
    if (!priceSeries || !volumeSeries) {
      return;
    }

    // A line, area or baseline series takes `{ time, value }`; the bar-shaped
    // ones take OHLC. Feeding the wrong shape draws nothing and logs nothing,
    // so the branch is on the same predicate the style itself defines.
    if (stylesShowsOhlc(chartStyle)) {
      const raw: Bar[] = candles.map((candle) => ({
        time: toSeconds(candle.timestamp),
        open: Number(candle.open),
        high: Number(candle.high),
        low: Number(candle.low),
        close: Number(candle.close),
      }));

      // Heikin-Ashi and Renko are different bars, not a different rendering
      // of the same ones. Both are computed client-side: nothing downstream
      // trades off them, and flipping styles should not wait on a round trip.
      let shaped = raw;
      if (chartStyle === "heikin_ashi") {
        shaped = heikinAshi(raw);
      } else if (chartStyle === "renko") {
        shaped = renko(raw);
      }

      // `transforms` works in plain seconds so it can be tested without the
      // charting library; the branded `Time` is applied here, at the boundary.
      const withTime = shaped.map((entry) => ({
        ...entry,
        time: entry.time as Time,
      }));

      // Renko already spreads its bricks onto strictly increasing seconds,
      // and several can legitimately share a source bar. Normalizing would
      // keep only the last of them.
      priceSeries.setData(
        chartStyle === "renko" ? withTime : normalize(withTime),
      );
    } else {
      priceSeries.setData(
        normalize(
          candles.map((candle) => ({
            time: toSeconds(candle.timestamp),
            value: Number(candle.close),
          })),
        ),
      );
    }

    // A Renko brick has no volume of its own — it is not a time period — and
    // drawing the candles' volume under it would pair each bar with whichever
    // brick happened to land on its timestamp.
    volumeSeries.setData(
      showVolume && !styleRewritesTimeAxis(chartStyle)
        ? normalize(
            candles.map((candle) => ({
              time: toSeconds(candle.timestamp),
              value: Number(candle.volume),
              color:
                Number(candle.close) >= Number(candle.open)
                  ? COLORS.volumeUp
                  : COLORS.volumeDown,
            })),
          )
        : [],
    );

    // Fit once, on the first data load. Refitting on every refresh would
    // yank the viewport back while the user is inspecting an older range.
    if (!hasFittedRef.current && candles.length > 0) {
      chartRef.current?.timeScale().fitContent();
      hasFittedRef.current = true;
    }
  }, [candles, showVolume, chartStyle, dataRevision]);

  // Indicator series.
  //
  // Rebuilt wholesale whenever the selection changes rather than diffed. The
  // set is small, the operation is a user action rather than a data refresh,
  // and a diff would have to track pane indices — which shift as oscillators
  // are added and removed — for no visible gain.
  //
  // Nothing is drawn while the price axis has been rewritten: on a Renko
  // chart the indicator's bar `i` and the chart's brick `i` are different
  // things, and a plausible-looking line over the wrong bricks is worse than
  // no line at all.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart) return;

    indicatorSeriesRef.current.forEach((series) => {
      try {
        chart.removeSeries(series);
      } catch {
        // The chart may already have torn the series down with a pane.
      }
    });
    indicatorSeriesRef.current = [];

    if (!indicators || indicators.lines.length === 0) return;
    if (styleRewritesTimeAxis(chartStyle)) return;

    const times = indicators.timestamps.map((stamp) =>
      Math.floor(Date.parse(stamp) / 1000),
    );

    // A null is a hole, not a zero. `whitespace` — a point with a time and no
    // value — is how the library is told to break the line there rather than
    // draw it down to the axis.
    const pointsOf = (values: (number | null)[]) =>
      normalize(
        values.map((value, index) => ({
          time: times[index] as Time,
          ...(value === null || value === undefined || !Number.isFinite(value)
            ? {}
            : { value }),
        })),
      );

    const { overlays, oscillatorGroups } = groupByPane(indicators.lines);

    overlays.forEach((line) => {
      const series = chart.addSeries(LineSeries, {
        color: colorFor(line.key),
        lineWidth: 1,
        priceLineVisible: false,
        lastValueVisible: false,
        crosshairMarkerVisible: false,
        title: line.label,
      });
      series.setData(pointsOf(line.values));
      indicatorSeriesRef.current.push(series);
    });

    oscillatorGroups.forEach((group) => {
      // One pane per group, so MACD's three lines share a scale and RSI does
      // not have to share one with OBV — whose values are volume-sized and
      // would flatten every 0–100 oscillator against the axis.
      const pane = chart.addPane();
      const paneIndex = pane.paneIndex();

      group.forEach((line) => {
        // A histogram for MACD's bars; a line for everything else. Drawing
        // the histogram as a line loses the sign change that is the whole
        // reason to look at it.
        const isHistogram = line.key.endsWith(".histogram");
        const series = isHistogram
          ? chart.addSeries(
              HistogramSeries,
              {
                color: colorFor(line.key),
                priceLineVisible: false,
                lastValueVisible: false,
                title: line.label,
              },
              paneIndex,
            )
          : chart.addSeries(
              LineSeries,
              {
                color: colorFor(line.key),
                lineWidth: 1,
                priceLineVisible: false,
                lastValueVisible: false,
                crosshairMarkerVisible: false,
                title: line.label,
              },
              paneIndex,
            );

        series.setData(pointsOf(line.values));
        indicatorSeriesRef.current.push(series);
      });

      // Keep the price pane dominant. Left to itself the library splits the
      // height evenly, and three oscillators would leave the candles in a
      // quarter of the chart.
      try {
        pane.setHeight(Math.max(60, Math.round(height * 0.18)));
      } catch {
        // Older builds do not expose setHeight; the default split still works.
      }
    });
  }, [indicators, chartStyle, height]);

  // Fills, marked on the price series.
  //
  // Rebuilt from scratch each time rather than appended to: a fill can be
  // undone by a reset, and a marker list that only ever grows would show
  // trades against a book that no longer contains them.
  useEffect(() => {
    const series = priceSeriesRef.current;
    if (!series) return;

    if (!trades || trades.length === 0) {
      markersRef.current?.setMarkers([]);
      return;
    }

    const markers: SeriesMarker<Time>[] = trades
      .slice()
      .sort((left, right) => left.time - right.time)
      .map((trade) => {
        const buy = trade.side === "buy";
        // Realised P&L belongs on the fill that closed the position, because
        // that is the fill it was realised by. An opening fill has none, and
        // labelling it with the position's running P&L would attribute a
        // number to the wrong moment.
        const pnl =
          trade.realizedPnl !== null && trade.realizedPnl !== undefined
            ? ` ${trade.realizedPnl >= 0 ? "+" : ""}${Math.round(trade.realizedPnl).toLocaleString(locale)}`
            : "";

        return {
          time: trade.time as UTCTimestamp,
          position: buy ? "belowBar" : "aboveBar",
          // Pointing at the bar it happened on, in the direction of the
          // trade, so side is readable without reading the text.
          shape: buy ? "arrowUp" : "arrowDown",
          color: buy ? COLORS.up : COLORS.down,
          text: `${buy ? "B" : "S"} ${trade.quantity.toLocaleString(locale, {
            maximumFractionDigits: 4,
          })}${pnl}`,
        } satisfies SeriesMarker<Time>;
      });

    if (markersRef.current) {
      markersRef.current.setMarkers(markers);
    } else {
      markersRef.current = createSeriesMarkers(series, markers);
    }
  }, [trades, locale, chartStyle, markPrice]);

  useEffect(() => {
    const median = medianRef.current;
    const outerUpper = outerUpperRef.current;
    const innerUpper = innerUpperRef.current;
    const innerLower = innerLowerRef.current;
    const outerLower = outerLowerRef.current;
    const forecastCandles = forecastCandlesRef.current;
    if (
      !median ||
      !outerUpper ||
      !innerUpper ||
      !innerLower ||
      !outerLower ||
      !forecastCandles
    ) {
      return;
    }

    if (!forecast || !showForecast || forecast.points.length === 0) {
      median.setData([]);
      outerUpper.setData([]);
      innerUpper.setData([]);
      innerLower.setData([]);
      outerLower.setData([]);
      Object.values(scenarioRefs.current).forEach((series) => series.setData([]));
      forecastCandles.setData([]);
      return;
    }

    // Anchor every forecast layer on the last real bar so the projection
    // visually grows out of the chart instead of floating beside it.
    const anchorTime = toSeconds(forecast.anchor_time);
    const anchor = forecast.anchor_price;

    median.setData(
      normalize([
        { time: anchorTime, value: anchor },
        ...forecast.points.map((point) => ({
          time: toSeconds(point.timestamp),
          value: point.median,
        })),
      ]),
    );

    // Every band starts at the anchor, so the cone opens from the last real
    // bar rather than appearing already spread.
    const points = forecast.points;
    const bound = (pick: (point: (typeof points)[number]) => number) =>
      normalize([
        { time: anchorTime, value: anchor },
        ...points.map((point) => ({
          time: toSeconds(point.timestamp),
          value: pick(point),
        })),
      ]);

    outerUpper.setData(bound((point) => point.upper_95));
    innerUpper.setData(bound((point) => point.upper_50));
    innerLower.setData(bound((point) => point.lower_50));
    outerLower.setData(bound((point) => point.lower_95));

    // A scenario's `prices` are one per step, aligned with `points`, so the
    // timestamps come from there rather than being recomputed — a path drawn
    // on a different time base would drift away from the cone containing it.
    for (const scenario of forecast.scenarios) {
      const series = scenarioRefs.current[scenario.key];
      if (!series) continue;
      series.setData(
        normalize([
          { time: anchorTime, value: anchor },
          ...scenario.prices
            .slice(0, points.length)
            .map((price, index) => ({
              time: toSeconds(points[index].timestamp),
              value: price,
            })),
        ]),
      );
    }

    forecastCandles.setData(
      normalize(
        forecast.candles.map((candle) => ({
          time: toSeconds(candle.timestamp),
          open: candle.open,
          high: candle.high,
          low: candle.low,
          close: candle.close,
        })),
      ),
    );
  }, [forecast, showForecast]);

  return (
    <div className="trading-chart-wrap" style={{ width: "100%", height }}>
      {drawingLabels && drawingScope && (
        <DrawingToolbar
          tool={tool}
          color={drawingColor}
          hasSelection={selectedDrawing !== null}
          count={drawings.length}
          labels={drawingLabels}
          onToolChange={setTool}
          onColorChange={setDrawingColor}
          onDeleteSelected={() => {
            persist(drawings.filter((entry) => entry.id !== selectedDrawing));
            setSelectedDrawing(null);
          }}
          onClearAll={() => {
            persist([]);
            setSelectedDrawing(null);
          }}
        />
      )}
      <div
        ref={containerRef}
        className="trading-chart"
        style={{ width: "100%", height: "100%" }}
        data-testid="trading-chart"
      />
      {drawingScope && (
        <ChartDrawings
          chart={chartReady ? chartRef.current : null}
          series={chartReady ? priceSeriesRef.current : null}
          drawings={drawings}
          tool={tool}
          color={drawingColor}
          selectedId={selectedDrawing}
          locale={locale}
          revision={dataRevision}
          onCommit={(drawing) => {
            persist([...drawings, drawing]);
            setSelectedDrawing(drawing.id);
            // The tool stays selected, so several lines can be drawn in a
            // row without reaching for the toolbar between each.
          }}
          onSelect={setSelectedDrawing}
        />
      )}
      {/* Positioned by the crosshair handler, which writes straight to the
          node — a re-render per mouse move would make the chart stutter. */}
      <div ref={tooltipRef} className="chart-tooltip" style={{ display: "none" }} />
    </div>
  );
};
