import React, { useEffect, useRef } from "react";
import {
  AreaSeries,
  CandlestickSeries,
  createChart,
  HistogramSeries,
  LineSeries,
  type IChartApi,
  type ISeriesApi,
  type Time,
  type UTCTimestamp,
} from "lightweight-charts";

import type { Candle, ChartForecast } from "../../services/trading";

/**
 * A TradingView-style price chart with the AI's projection drawn as a
 * continuation of the live candles.
 *
 * The forecast is rendered as three layers so a beginner can read it at a
 * glance without understanding percentiles:
 *
 * 1. A shaded band from the 5th to the 95th percentile — "realistically, it
 *    ends up somewhere in here".
 * 2. A dashed median line — "this is the single most likely path".
 * 3. Hollow projected candles — visually distinct from the solid real ones so
 *    the future is never mistaken for the past.
 *
 * The band is built from two stacked area series rather than one, because the
 * library has no native range series: an opaque upper area is drawn first and
 * a background-coloured lower area is drawn on top to "cut out" everything
 * below the lower bound.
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
  forecastBand: "rgba(240, 185, 11, 0.16)",
  forecastUp: "rgba(38, 166, 154, 0.55)",
  forecastDown: "rgba(239, 83, 80, 0.55)",
};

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
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const priceSeriesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const volumeSeriesRef = useRef<ISeriesApi<"Histogram"> | null>(null);
  const forecastCandlesRef = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const medianRef = useRef<ISeriesApi<"Line"> | null>(null);
  const bandUpperRef = useRef<ISeriesApi<"Area"> | null>(null);
  const bandLowerRef = useRef<ISeriesApi<"Area"> | null>(null);
  const hasFittedRef = useRef(false);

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

    priceSeriesRef.current = chart.addSeries(CandlestickSeries, {
      upColor: COLORS.up,
      downColor: COLORS.down,
      borderUpColor: COLORS.up,
      borderDownColor: COLORS.down,
      wickUpColor: COLORS.up,
      wickDownColor: COLORS.down,
    });

    volumeSeriesRef.current = chart.addSeries(HistogramSeries, {
      priceFormat: { type: "volume" },
      priceScaleId: "volume",
    });
    // Pin volume to the bottom fifth so it never fights the price series.
    chart.priceScale("volume").applyOptions({
      scaleMargins: { top: 0.82, bottom: 0 },
    });

    bandUpperRef.current = chart.addSeries(AreaSeries, {
      lineColor: "rgba(0,0,0,0)",
      topColor: COLORS.forecastBand,
      bottomColor: COLORS.forecastBand,
      lineWidth: 1,
      priceLineVisible: false,
      lastValueVisible: false,
      crosshairMarkerVisible: false,
    });
    bandLowerRef.current = chart.addSeries(AreaSeries, {
      lineColor: "rgba(0,0,0,0)",
      topColor: COLORS.background,
      bottomColor: COLORS.background,
      lineWidth: 1,
      priceLineVisible: false,
      lastValueVisible: false,
      crosshairMarkerVisible: false,
    });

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

    medianRef.current = chart.addSeries(LineSeries, {
      color: COLORS.forecastLine,
      lineWidth: 2,
      lineStyle: 2,
      priceLineVisible: false,
      lastValueVisible: true,
      crosshairMarkerVisible: true,
    });

    if (onCrosshairMove) {
      chart.subscribeCrosshairMove((param) => {
        const priceSeries = priceSeriesRef.current;
        if (!priceSeries || !param.time) {
          onCrosshairMove(null);
          return;
        }
        const bar = param.seriesData.get(priceSeries) as
          | { close?: number }
          | undefined;
        onCrosshairMove(bar?.close ?? null);
      });
    }

    return () => {
      chart.remove();
      chartRef.current = null;
      priceSeriesRef.current = null;
      volumeSeriesRef.current = null;
      forecastCandlesRef.current = null;
      medianRef.current = null;
      bandUpperRef.current = null;
      bandLowerRef.current = null;
      hasFittedRef.current = false;
    };
    // `onCrosshairMove` is intentionally excluded: a new callback identity on
    // every render would tear down and rebuild the whole chart.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [locale]);

  useEffect(() => {
    const priceSeries = priceSeriesRef.current;
    const volumeSeries = volumeSeriesRef.current;
    if (!priceSeries || !volumeSeries) {
      return;
    }

    const bars = normalize(
      candles.map((candle) => ({
        time: toSeconds(candle.timestamp),
        open: Number(candle.open),
        high: Number(candle.high),
        low: Number(candle.low),
        close: Number(candle.close),
      })),
    );
    priceSeries.setData(bars);

    volumeSeries.setData(
      showVolume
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
    if (!hasFittedRef.current && bars.length > 0) {
      chartRef.current?.timeScale().fitContent();
      hasFittedRef.current = true;
    }
  }, [candles, showVolume]);

  useEffect(() => {
    const median = medianRef.current;
    const bandUpper = bandUpperRef.current;
    const bandLower = bandLowerRef.current;
    const forecastCandles = forecastCandlesRef.current;
    if (!median || !bandUpper || !bandLower || !forecastCandles) {
      return;
    }

    if (!forecast || !showForecast || forecast.points.length === 0) {
      median.setData([]);
      bandUpper.setData([]);
      bandLower.setData([]);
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

    bandUpper.setData(
      normalize([
        { time: anchorTime, value: anchor },
        ...forecast.points.map((point) => ({
          time: toSeconds(point.timestamp),
          value: point.upper_95,
        })),
      ]),
    );

    bandLower.setData(
      normalize([
        { time: anchorTime, value: anchor },
        ...forecast.points.map((point) => ({
          time: toSeconds(point.timestamp),
          value: point.lower_95,
        })),
      ]),
    );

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
    <div
      ref={containerRef}
      className="trading-chart"
      style={{ width: "100%", height }}
      data-testid="trading-chart"
    />
  );
};
