//! Every indicator series must be a function of the past alone.
//!
//! The check: compute each series over 120 bars, then over the first 80 of
//! those, and require entry 79 to be identical. An indicator that averaged a
//! centred window, peeked at the next bar, or normalised against the whole
//! series would pass every "does it look right on a chart" review and fail
//! here — and would make every backtest built on it unreproducible live.
//!
//! Ichimoku's spans are the interesting case. They are *displaced forward*,
//! so the value plotted at bar 79 was computed at bar 53. That is a shift of
//! already-known data into the future, not a read of the future, and it must
//! survive truncation unchanged. The lagging line is the opposite: it holds a
//! close from 26 bars ahead, so it is genuinely unavailable at evaluation time
//! and is asserted to differ rather than quietly waved through.

use aureon_core::{
    indicators::{
        adx, atr, bollinger_bands, cci, ema, ichimoku, macd, mfi, obv, rsi, sma, stochastic,
        volume_surge, vwap, williams_r, wma, PriceSource, Series,
    },
    Candle,
};
use chrono::{Duration, TimeZone, Utc};
use rust_decimal::Decimal;

const PIVOT: usize = 79;

fn series() -> Vec<Candle> {
    let start = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
    let decimal = |value: f64| {
        Decimal::from_f64_retain(value)
            .unwrap_or_default()
            .round_dp(8)
    };

    (0..120)
        .map(|index| {
            let base = 100.0 + (index as f64 * 0.31).sin() * 9.0 + index as f64 * 0.05;
            let close = base + (index as f64 * 1.7).cos();
            // Volume varies too, so the volume indicators are exercised
            // against something other than a constant.
            let volume = 1_000.0 + (index as f64 * 0.9).sin().abs() * 4_000.0;
            Candle {
                timestamp: start + Duration::days(index),
                open: decimal(base),
                high: decimal(base.max(close) + 1.2),
                low: decimal(base.min(close) - 1.2),
                close: decimal(close),
                volume: decimal(volume),
            }
        })
        .collect()
}

fn closes(candles: &[Candle]) -> Vec<f64> {
    PriceSource::Close.extract(candles)
}

fn assert_stable(name: &str, full: &Series, truncated: &Series) {
    assert_eq!(
        full.get(PIVOT).copied().flatten(),
        truncated.get(PIVOT).copied().flatten(),
        "{name} at bar {PIVOT} changed when 40 future bars were added"
    );
}

#[test]
fn no_indicator_series_reads_a_future_bar() {
    let full = series();
    let past = &full[..=PIVOT];
    let full_closes = closes(&full);
    let past_closes = closes(past);

    assert_stable("SMA", &sma(&full_closes, 20), &sma(&past_closes, 20));
    assert_stable("EMA", &ema(&full_closes, 20), &ema(&past_closes, 20));
    assert_stable("WMA", &wma(&full_closes, 20), &wma(&past_closes, 20));
    assert_stable("RSI", &rsi(&full_closes, 14), &rsi(&past_closes, 14));
    assert_stable("ATR", &atr(&full, 14), &atr(past, 14));
    assert_stable("CCI", &cci(&full, 20), &cci(past, 20));
    assert_stable("MFI", &mfi(&full, 14), &mfi(past, 14));
    assert_stable("OBV", &obv(&full), &obv(past));
    assert_stable("VWAP", &vwap(&full), &vwap(past));
    assert_stable("Williams %R", &williams_r(&full, 14), &williams_r(past, 14));
    assert_stable(
        "volume surge",
        &volume_surge(&full, 20),
        &volume_surge(past, 20),
    );

    let full_macd = macd(&full_closes, 12, 26, 9);
    let past_macd = macd(&past_closes, 12, 26, 9);
    assert_stable("MACD", &full_macd.macd, &past_macd.macd);
    assert_stable("MACD signal", &full_macd.signal, &past_macd.signal);
    assert_stable("MACD histogram", &full_macd.histogram, &past_macd.histogram);

    let full_adx = adx(&full, 14);
    let past_adx = adx(past, 14);
    assert_stable("ADX", &full_adx.adx, &past_adx.adx);
    assert_stable("+DI", &full_adx.plus_di, &past_adx.plus_di);
    assert_stable("-DI", &full_adx.minus_di, &past_adx.minus_di);

    let full_bands = bollinger_bands(&full, 20, 2.0, PriceSource::Close);
    let past_bands = bollinger_bands(past, 20, 2.0, PriceSource::Close);
    assert_stable("Bollinger upper", &full_bands.upper, &past_bands.upper);
    assert_stable("Bollinger lower", &full_bands.lower, &past_bands.lower);
    assert_stable("Bollinger width", &full_bands.width, &past_bands.width);

    let full_stochastic = stochastic(&full, 14, 3, 3);
    let past_stochastic = stochastic(past, 14, 3, 3);
    assert_stable("Stochastic %K", &full_stochastic.k, &past_stochastic.k);
    assert_stable("Stochastic %D", &full_stochastic.d, &past_stochastic.d);

    let full_cloud = ichimoku(&full, 9, 26, 52);
    let past_cloud = ichimoku(past, 9, 26, 52);
    assert_stable("Tenkan-sen", &full_cloud.conversion, &past_cloud.conversion);
    assert_stable("Kijun-sen", &full_cloud.base, &past_cloud.base);
    assert_stable("Senkou span A", &full_cloud.span_a, &past_cloud.span_a);
    assert_stable("Senkou span B", &full_cloud.span_b, &past_cloud.span_b);
}

#[test]
fn mutating_the_future_leaves_the_past_untouched() {
    // The complementary check. Truncation could in principle be survived by an
    // indicator that reads ahead but happens to hit the same value; a bar that
    // is present but *different* cannot be.
    let full = series();
    let mut mutated = full.clone();
    for candle in mutated.iter_mut().skip(PIVOT + 1) {
        candle.close *= Decimal::from(5);
        candle.high *= Decimal::from(5);
        candle.low *= Decimal::from(5);
        candle.volume *= Decimal::from(20);
    }

    let original = closes(&full);
    let changed = closes(&mutated);

    assert_stable("SMA", &sma(&original, 20), &sma(&changed, 20));
    assert_stable("RSI", &rsi(&original, 14), &rsi(&changed, 14));
    assert_stable("ATR", &atr(&full, 14), &atr(&mutated, 14));
    assert_stable("MFI", &mfi(&full, 14), &mfi(&mutated, 14));
    assert_stable("VWAP", &vwap(&full), &vwap(&mutated));
    assert_stable("OBV", &obv(&full), &obv(&mutated));
    assert_stable("ADX", &adx(&full, 14).adx, &adx(&mutated, 14).adx);
    assert_stable(
        "Senkou span A",
        &ichimoku(&full, 9, 26, 52).span_a,
        &ichimoku(&mutated, 9, 26, 52).span_a,
    );
}

#[test]
fn the_lagging_line_is_the_one_thing_that_does_hold_future_data() {
    // Chikou span plots today's close 26 bars back, so the entry at bar 79
    // *is* a close from bar 105. Asserting that keeps the displacement
    // documented as deliberate: nothing may evaluate a rule against it as
    // though it were known at bar 79.
    let full = series();
    let past = &full[..=PIVOT];

    let with_future = ichimoku(&full, 9, 26, 52).lagging[PIVOT];
    let without = ichimoku(past, 9, 26, 52).lagging[PIVOT];

    assert!(with_future.is_some());
    assert!(
        without.is_none(),
        "the lagging line cannot be known at the bar it is plotted on"
    );
}
