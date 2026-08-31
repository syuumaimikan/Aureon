//! Candle fixtures shared by the crate's tests.

use aureon_core::Candle;
use chrono::{Duration, TimeZone, Utc};
use rust_decimal::Decimal;

fn decimal(value: f64) -> Decimal {
    Decimal::from_f64_retain(value)
        .unwrap_or_default()
        .round_dp(8)
}

fn build(rows: Vec<(f64, f64, f64, f64, f64)>) -> Vec<Candle> {
    let start = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
    rows.into_iter()
        .enumerate()
        .map(|(index, (open, high, low, close, volume))| Candle {
            timestamp: start + Duration::days(index as i64),
            open: decimal(open),
            high: decimal(high),
            low: decimal(low),
            close: decimal(close),
            volume: decimal(volume),
        })
        .collect()
}

/// A straight line of `bars`, moving `step` per bar from `start`.
pub fn ramp(bars: usize, start: f64, step: f64) -> Vec<Candle> {
    build(
        (0..bars)
            .map(|index| {
                let close = start + step * index as f64;
                let open = close - step;
                (
                    open,
                    open.max(close) + step.abs() * 0.3,
                    open.min(close) - step.abs() * 0.3,
                    close,
                    1_000.0,
                )
            })
            .collect(),
    )
}

/// A series that never moves, on constant volume.
pub fn flat_series(bars: usize, price: f64) -> Vec<Candle> {
    build(vec![(price, price, price, price, 1_000.0); bars])
}

/// A flat series whose final bar trades `multiple` times the usual volume.
pub fn spike_volume_on_last_bar(bars: usize, multiple: f64) -> Vec<Candle> {
    let mut candles = flat_series(bars, 100.0);
    if let Some(last) = candles.last_mut() {
        last.volume = decimal(1_000.0 * multiple);
    }
    candles
}
