use chrono::{DateTime, Utc};
use rust_decimal::{prelude::ToPrimitive, Decimal};

use crate::Candle;

pub fn current_utc_timestamp() -> DateTime<Utc> {
    Utc::now()
}

#[inline]
pub fn decimal_to_f64(value: &Decimal) -> f64 {
    value.to_f64().unwrap_or(0.0)
}

pub fn candle_closes_to_f64(candles: &[Candle]) -> Vec<f64> {
    candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.close))
        .collect()
}

pub fn candle_volumes_to_f64(candles: &[Candle]) -> Vec<f64> {
    candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.volume))
        .collect()
}
