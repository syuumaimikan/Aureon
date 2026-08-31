//! Computed indicator series for one instrument.
//!
//! The client asks for a spec like `sma:20,rsi:14,macd:12:26:9` and gets back
//! series aligned bar-for-bar with the candles it already holds. Two decisions
//! shape the response:
//!
//! **Nulls are preserved.** A warm-up entry comes back as `null`, not `0`, and
//! not omitted. Dropping the holes would shift every remaining point onto the
//! wrong bar; filling them with zero would draw a moving average diving to the
//! x-axis for its first twenty bars. `null` is the only rendering a chart can
//! do something sensible with.
//!
//! **The timestamps come with it.** The caller could zip against its own
//! candles, but it would have to trust that this endpoint and its chart
//! fetched the same window — and a one-bar disagreement is invisible until an
//! indicator sits a bar off its price. Sending the timestamps makes the
//! alignment checkable.

use std::{str::FromStr, sync::Arc};

use aureon_core::{
    indicators::{
        adx, atr, bollinger_bands, cci, ema, fibonacci_retracement, ichimoku, macd, mfi, obv, rsi,
        sma, stochastic, volume_surge, vwap, williams_r, wma, FibonacciLevels, PriceSource, Series,
    },
    AssetClass, Timeframe,
};
use axum::{
    extract::{Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{build_instrument, historical_request, load_candles},
    state::AppState,
};

/// How many indicator specs one request may ask for.
///
/// Each one is cheap, but the response is a series per line and an unbounded
/// list would let a single URL ask for megabytes.
const MAX_SPECS: usize = 12;

#[derive(Debug, Deserialize)]
pub struct IndicatorQuery {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    #[serde(default = "default_timeframe")]
    pub timeframe: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// Comma-separated specs, each `name[:param[:param...]]`.
    pub indicators: String,
}

fn default_timeframe() -> String {
    "d1".to_string()
}
fn default_limit() -> usize {
    300
}

/// One drawable line.
#[derive(Debug, Clone, Serialize)]
pub struct IndicatorLine {
    /// Stable identifier: `sma_20`, `macd_12_26_9.signal`.
    pub key: String,
    /// What to label it on the chart.
    pub label: String,
    /// `overlay` draws on the price scale; `oscillator` needs its own pane.
    pub pane: &'static str,
    /// A fixed 0–100 scale, where the indicator has one, so a pane can be
    /// drawn with its overbought and oversold lines before any data arrives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f64; 2]>,
    /// One entry per candle. `null` while the indicator is warming up.
    pub values: Series,
}

#[derive(Debug, Serialize)]
pub struct IndicatorResponse {
    pub symbol: String,
    pub timeframe: String,
    /// The bar times the series line up with, oldest first.
    pub timestamps: Vec<DateTime<Utc>>,
    pub lines: Vec<IndicatorLine>,
    /// Retracement levels, when `fib` was asked for. Not a series — a grid of
    /// horizontal lines over one swing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fibonacci: Option<FibonacciLevels>,
    /// The Ichimoku cloud past the final bar, when `ichimoku` was asked for.
    /// Held apart from the aligned series because it has no candle to sit on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub future_cloud: Vec<FutureCloudPoint>,
    /// Specs that were not recognised, echoed rather than silently dropped so
    /// a typo shows up as a message instead of a missing line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FutureCloudPoint {
    pub span_a: f64,
    pub span_b: f64,
}

/// A parsed `name:param:param` spec.
struct Spec {
    name: String,
    params: Vec<usize>,
    /// The raw text, echoed back when nothing matches.
    raw: String,
}

impl Spec {
    fn parse(raw: &str) -> Self {
        let mut parts = raw.trim().split(':');
        let name = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
        let params = parts
            .filter_map(|part| part.trim().parse::<usize>().ok())
            .collect();
        Self {
            name,
            params,
            raw: raw.trim().to_string(),
        }
    }

    /// Parameter `index`, or `fallback`, clamped to something a series can
    /// actually be computed over. An unbounded period from a query string
    /// would let one request allocate against a window larger than the data.
    fn period(&self, index: usize, fallback: usize) -> usize {
        self.params
            .get(index)
            .copied()
            .unwrap_or(fallback)
            .clamp(1, 500)
    }
}

pub async fn get_indicators(
    State(state): State<Arc<AppState>>,
    Query(query): Query<IndicatorQuery>,
) -> Result<Json<IndicatorResponse>, ApiError> {
    let asset_class = AssetClass::from_str(&query.asset_class)
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = Timeframe::from_str(&query.timeframe)
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;

    let specs: Vec<Spec> = query
        .indicators
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .take(MAX_SPECS)
        .map(Spec::parse)
        .collect();

    if specs.is_empty() {
        return Err(ApiError::BadRequest(
            "indicators must name at least one indicator".to_string(),
        ));
    }

    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;
    let request = historical_request(instrument.clone(), timeframe, query.limit.clamp(30, 2_000))?;
    let (_, candles) = load_candles(&state, request).await?;

    if candles.is_empty() {
        return Err(ApiError::ServiceUnavailable(
            "no price history to compute indicators from".to_string(),
        ));
    }

    let closes = PriceSource::Close.extract(&candles);
    let mut lines = Vec::new();
    let mut fibonacci = None;
    let mut future_cloud = Vec::new();
    let mut unknown = Vec::new();

    for spec in &specs {
        match spec.name.as_str() {
            "sma" | "ema" | "wma" => {
                let period = spec.period(0, 20);
                let values = match spec.name.as_str() {
                    "ema" => ema(&closes, period),
                    "wma" => wma(&closes, period),
                    _ => sma(&closes, period),
                };
                lines.push(IndicatorLine {
                    key: format!("{}_{period}", spec.name),
                    label: format!("{}({period})", spec.name.to_uppercase()),
                    pane: "overlay",
                    scale: None,
                    values,
                });
            }

            "rsi" => {
                let period = spec.period(0, 14);
                lines.push(IndicatorLine {
                    key: format!("rsi_{period}"),
                    label: format!("RSI({period})"),
                    pane: "oscillator",
                    scale: Some([0.0, 100.0]),
                    values: rsi(&closes, period),
                });
            }

            "macd" => {
                let fast = spec.period(0, 12);
                let slow = spec.period(1, 26);
                let signal = spec.period(2, 9);
                let series = macd(&closes, fast, slow, signal);
                let base = format!("macd_{fast}_{slow}_{signal}");
                for (suffix, label, values) in [
                    ("macd", format!("MACD({fast},{slow})"), series.macd),
                    ("signal", format!("Signal({signal})"), series.signal),
                    ("histogram", "Histogram".to_string(), series.histogram),
                ] {
                    lines.push(IndicatorLine {
                        key: format!("{base}.{suffix}"),
                        label,
                        pane: "oscillator",
                        scale: None,
                        values,
                    });
                }
            }

            "bb" | "bollinger" => {
                let period = spec.period(0, 20);
                // The multiplier is a fraction of a standard deviation, so it
                // is taken in tenths — `bb:20:20` is the conventional 2.0.
                let multiplier = spec.params.get(1).copied().unwrap_or(20) as f64 / 10.0;
                let bands = bollinger_bands(&candles, period, multiplier, PriceSource::Close);
                let base = format!("bb_{period}");
                for (suffix, label, values) in [
                    ("upper", "Bollinger upper", bands.upper),
                    ("middle", "Bollinger middle", bands.middle),
                    ("lower", "Bollinger lower", bands.lower),
                ] {
                    lines.push(IndicatorLine {
                        key: format!("{base}.{suffix}"),
                        label: label.to_string(),
                        pane: "overlay",
                        scale: None,
                        values,
                    });
                }
            }

            "atr" => {
                let period = spec.period(0, 14);
                lines.push(IndicatorLine {
                    key: format!("atr_{period}"),
                    label: format!("ATR({period})"),
                    pane: "oscillator",
                    scale: None,
                    values: atr(&candles, period),
                });
            }

            "adx" => {
                let period = spec.period(0, 14);
                let series = adx(&candles, period);
                let base = format!("adx_{period}");
                for (suffix, label, values) in [
                    ("adx", format!("ADX({period})"), series.adx),
                    ("plus_di", "+DI".to_string(), series.plus_di),
                    ("minus_di", "-DI".to_string(), series.minus_di),
                ] {
                    lines.push(IndicatorLine {
                        key: format!("{base}.{suffix}"),
                        label,
                        pane: "oscillator",
                        scale: Some([0.0, 100.0]),
                        values,
                    });
                }
            }

            "cci" => {
                let period = spec.period(0, 20);
                lines.push(IndicatorLine {
                    key: format!("cci_{period}"),
                    label: format!("CCI({period})"),
                    pane: "oscillator",
                    scale: None,
                    values: cci(&candles, period),
                });
            }

            "stoch" | "stochastic" => {
                let period = spec.period(0, 14);
                let smooth_k = spec.period(1, 3);
                let smooth_d = spec.period(2, 3);
                let series = stochastic(&candles, period, smooth_k, smooth_d);
                let base = format!("stoch_{period}_{smooth_k}_{smooth_d}");
                for (suffix, label, values) in [("k", "%K", series.k), ("d", "%D", series.d)] {
                    lines.push(IndicatorLine {
                        key: format!("{base}.{suffix}"),
                        label: label.to_string(),
                        pane: "oscillator",
                        scale: Some([0.0, 100.0]),
                        values,
                    });
                }
            }

            "willr" | "williams" => {
                let period = spec.period(0, 14);
                lines.push(IndicatorLine {
                    key: format!("willr_{period}"),
                    label: format!("Williams %R({period})"),
                    pane: "oscillator",
                    scale: Some([-100.0, 0.0]),
                    values: williams_r(&candles, period),
                });
            }

            "mfi" => {
                let period = spec.period(0, 14);
                lines.push(IndicatorLine {
                    key: format!("mfi_{period}"),
                    label: format!("MFI({period})"),
                    pane: "oscillator",
                    scale: Some([0.0, 100.0]),
                    values: mfi(&candles, period),
                });
            }

            "vwap" => {
                lines.push(IndicatorLine {
                    key: "vwap".to_string(),
                    label: "VWAP".to_string(),
                    pane: "overlay",
                    scale: None,
                    values: vwap(&candles),
                });
            }

            "obv" => {
                lines.push(IndicatorLine {
                    key: "obv".to_string(),
                    label: "OBV".to_string(),
                    pane: "oscillator",
                    scale: None,
                    values: obv(&candles),
                });
            }

            "volume_surge" | "rvol" => {
                let period = spec.period(0, 20);
                lines.push(IndicatorLine {
                    key: format!("rvol_{period}"),
                    label: format!("Relative volume ({period})"),
                    pane: "oscillator",
                    scale: None,
                    values: volume_surge(&candles, period),
                });
            }

            "ichimoku" => {
                let conversion = spec.period(0, 9);
                let base_period = spec.period(1, 26);
                let span_b_period = spec.period(2, 52);
                let cloud = ichimoku(&candles, conversion, base_period, span_b_period);
                // Taken before the lines are moved out of `cloud`.
                future_cloud = cloud
                    .future_cloud()
                    .into_iter()
                    .map(|(span_a, span_b)| FutureCloudPoint { span_a, span_b })
                    .collect();
                for (suffix, label, values) in [
                    ("conversion", "Tenkan-sen", cloud.conversion),
                    ("base", "Kijun-sen", cloud.base),
                    ("span_a", "Senkou span A", cloud.span_a),
                    ("span_b", "Senkou span B", cloud.span_b),
                    ("lagging", "Chikou span", cloud.lagging),
                ] {
                    lines.push(IndicatorLine {
                        key: format!("ichimoku.{suffix}"),
                        label: label.to_string(),
                        pane: "overlay",
                        scale: None,
                        values,
                    });
                }
            }

            "fib" | "fibonacci" => {
                let lookback = spec.period(0, 120);
                fibonacci = fibonacci_retracement(&candles, lookback);
            }

            _ => unknown.push(spec.raw.clone()),
        }
    }

    Ok(Json(IndicatorResponse {
        symbol: instrument.symbol,
        timeframe: timeframe.to_string(),
        timestamps: candles.iter().map(|candle| candle.timestamp).collect(),
        lines,
        fibonacci,
        future_cloud,
        unknown,
    }))
}

#[cfg(test)]
mod tests {
    use super::Spec;

    #[test]
    fn a_bare_name_parses_with_no_parameters() {
        let spec = Spec::parse("vwap");
        assert_eq!(spec.name, "vwap");
        assert!(spec.params.is_empty());
        assert_eq!(spec.period(0, 14), 14);
    }

    #[test]
    fn parameters_are_read_positionally() {
        let spec = Spec::parse("macd:12:26:9");
        assert_eq!(spec.name, "macd");
        assert_eq!(spec.period(0, 0), 12);
        assert_eq!(spec.period(1, 0), 26);
        assert_eq!(spec.period(2, 0), 9);
    }

    #[test]
    fn names_are_case_insensitive_and_trimmed() {
        let spec = Spec::parse("  RSI:14 ");
        assert_eq!(spec.name, "rsi");
        assert_eq!(spec.period(0, 0), 14);
    }

    #[test]
    fn a_junk_parameter_falls_back_rather_than_failing_the_request() {
        // One malformed period should not lose the other eleven indicators in
        // the same request.
        let spec = Spec::parse("sma:abc");
        assert_eq!(spec.name, "sma");
        assert_eq!(spec.period(0, 20), 20);
    }

    #[test]
    fn periods_are_clamped_to_a_computable_window() {
        // A period from a query string is attacker-controlled; an unbounded
        // one would allocate against a window far larger than the data.
        assert_eq!(Spec::parse("sma:0").period(0, 20), 1);
        assert_eq!(Spec::parse("sma:999999").period(0, 20), 500);
    }

    #[test]
    fn the_raw_text_survives_for_the_unknown_list() {
        assert_eq!(Spec::parse(" wat:3 ").raw, "wat:3");
    }
}
