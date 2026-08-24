//! Forward price paths for the chart.
//!
//! The predictors return a distribution over *returns*. The chart needs a
//! distribution over *prices*, laid out on future bar timestamps so it can be
//! drawn as a continuation of the live candles. This module does that
//! conversion and nothing else: it never invents a direction of its own, it
//! only projects the prediction it is handed.
//!
//! Price paths are lognormal: `P(t) = P0 * exp(mu * t + sigma * sqrt(t) * z)`.
//! `mu` comes from the prediction's expected return spread across the horizon,
//! `sigma` from realized per-bar volatility widened by model uncertainty. That
//! is why the band fans out with the square root of time instead of linearly.

use aureon_core::{
    candle_closes_to_f64, decimal_to_f64, AiPrediction, AssetClass, Candle,
    DirectionalProbabilities, InstrumentId, SignalDirection, Timeframe,
};
use chrono::{DateTime, Datelike, Duration, Utc, Weekday};
use serde::{Deserialize, Serialize};

/// When a market is open, for the purpose of placing future bars.
///
/// Without this a daily stock forecast puts bars on Saturday and Sunday, and
/// the chart shows a projection for days the exchange is shut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionCalendar {
    /// Trades every day: crypto.
    Continuous,
    /// Weekdays only: equities, ETFs, indices, FX, and futures.
    ///
    /// Exchange holidays are not modelled — that needs a per-venue calendar,
    /// and being off by one holiday is far less wrong than drawing weekends.
    Weekdays,
}

impl SessionCalendar {
    /// The calendar an asset class trades on.
    pub fn for_asset_class(asset_class: AssetClass) -> Self {
        match asset_class {
            AssetClass::Crypto => Self::Continuous,
            AssetClass::Stock
            | AssetClass::Etf
            | AssetClass::Forex
            | AssetClass::Commodity
            | AssetClass::Index => Self::Weekdays,
        }
    }

    fn is_open(&self, timestamp: DateTime<Utc>) -> bool {
        match self {
            Self::Continuous => true,
            Self::Weekdays => !matches!(timestamp.weekday(), Weekday::Sat | Weekday::Sun),
        }
    }

    /// Advance `from` by `bar_seconds`, skipping over any closed days.
    fn next_bar(&self, from: DateTime<Utc>, bar_seconds: i64) -> DateTime<Utc> {
        let mut candidate = from + Duration::seconds(bar_seconds);
        // A whole weekend is at most two skips for daily bars, but intraday
        // bars need many; cap the walk so a bad calendar cannot spin forever.
        for _ in 0..(2 * 24 * 60) {
            if self.is_open(candidate) {
                return candidate;
            }
            candidate += Duration::seconds(bar_seconds);
        }
        candidate
    }
}

/// One future bar of the projected distribution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastPoint {
    pub timestamp: DateTime<Utc>,
    /// 1-based bar offset from the last real candle.
    pub step: u32,
    /// Median (50th percentile) projected price.
    pub median: f64,
    /// 5th percentile — the realistic bad case.
    pub lower_95: f64,
    /// 95th percentile — the realistic good case.
    pub upper_95: f64,
    /// 25th percentile.
    pub lower_50: f64,
    /// 75th percentile.
    pub upper_50: f64,
}

/// A projected candle so the forecast can render in the same series style as
/// the live chart rather than as a bare line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastCandle {
    pub timestamp: DateTime<Utc>,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
}

/// A named what-if path drawn alongside the median.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastScenario {
    /// Stable key for the frontend to localize: `bullish` / `base` / `bearish`.
    pub key: String,
    /// Probability the outcome lands at or beyond this path.
    pub probability: f64,
    /// Total return of the path over the whole horizon.
    pub total_return: f64,
    pub end_price: f64,
    pub prices: Vec<f64>,
}

/// A beginner-readable reading of the forecast, in both shipped languages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastNarrative {
    pub summary_en: String,
    pub summary_ja: String,
    /// Short, factual drivers. Every entry is derived from a computed value.
    pub drivers_en: Vec<String>,
    pub drivers_ja: Vec<String>,
    /// 0-3 star readability score for how trustworthy this forecast is.
    pub reliability_stars: u8,
}

/// Everything the chart needs to draw the AI's view of the future.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartForecast {
    pub instrument: InstrumentId,
    pub timeframe: Timeframe,
    pub generated_at: DateTime<Utc>,
    /// Last real close the projection is anchored to.
    pub anchor_price: f64,
    pub anchor_time: DateTime<Utc>,
    pub horizon_steps: u32,
    pub horizon_minutes: u32,
    pub bar_seconds: i64,
    pub session: SessionCalendar,
    pub points: Vec<ForecastPoint>,
    pub candles: Vec<ForecastCandle>,
    pub scenarios: Vec<ForecastScenario>,
    pub expected_return: f64,
    pub confidence: f64,
    pub uncertainty: f64,
    /// Per-bar volatility used to build the cone.
    pub bar_volatility: f64,
    pub signal: SignalDirection,
    pub probabilities: DirectionalProbabilities,
    pub model_version: String,
    pub narrative: ForecastNarrative,
}

/// z-scores for the percentile bands.
const Z_95: f64 = 1.6449;
const Z_50: f64 = 0.6745;

pub struct ForecastEngine;

impl ForecastEngine {
    /// Project `prediction` forward over `horizon_steps` bars of `timeframe`.
    ///
    /// Returns `None` when there is not enough price history to estimate
    /// volatility — a forecast without an error band would be misleading.
    pub fn project(
        candles: &[Candle],
        prediction: &AiPrediction,
        timeframe: Timeframe,
        horizon_steps: u32,
        session: SessionCalendar,
    ) -> Option<ChartForecast> {
        if candles.len() < 5 || horizon_steps == 0 {
            return None;
        }

        let last = candles.last()?;
        let anchor_price = decimal_to_f64(&last.close);
        if anchor_price <= 0.0 {
            return None;
        }

        let horizon_steps = horizon_steps.min(500);
        let bar_seconds = timeframe.bar_duration().num_seconds().max(1);
        let bar_volatility = per_bar_volatility(candles).max(1e-6);
        let expected_return = decimal_to_f64(&prediction.expected_return);

        // Total drift is spread over the horizon in log space so compounding
        // lands exactly on the predicted return at the final bar.
        let total_log_drift = (1.0 + expected_return.clamp(-0.9, 4.0)).ln();
        let drift_per_bar = total_log_drift / horizon_steps as f64;

        // Model uncertainty widens the band beyond realized volatility: a
        // low-confidence call must not draw a deceptively tight cone.
        let uncertainty_multiplier = 1.0 + prediction.uncertainty_entropy.clamp(0.0, 1.0) * 0.8;
        let effective_sigma = bar_volatility * uncertainty_multiplier;

        let mut points = Vec::with_capacity(horizon_steps as usize);
        let mut candles_out = Vec::with_capacity(horizon_steps as usize);
        let mut previous_close = anchor_price;
        let mut timestamp = last.timestamp;

        for step in 1..=horizon_steps {
            let elapsed = step as f64;
            let spread = effective_sigma * elapsed.sqrt();
            let median = anchor_price * (drift_per_bar * elapsed).exp();
            timestamp = session.next_bar(timestamp, bar_seconds);

            let point = ForecastPoint {
                timestamp,
                step,
                median,
                lower_95: median * (-Z_95 * spread).exp(),
                upper_95: median * (Z_95 * spread).exp(),
                lower_50: median * (-Z_50 * spread).exp(),
                upper_50: median * (Z_50 * spread).exp(),
            };

            // The projected candle is the median path; its wick shows the
            // 50% band so a beginner sees the uncertainty without reading
            // the cone.
            candles_out.push(ForecastCandle {
                timestamp,
                open: previous_close,
                high: previous_close.max(point.upper_50),
                low: previous_close.min(point.lower_50),
                close: median,
            });
            previous_close = median;
            points.push(point);
        }

        let scenarios = build_scenarios(&points, anchor_price);
        let horizon_minutes =
            ((bar_seconds * horizon_steps as i64) / 60).clamp(1, u32::MAX as i64) as u32;
        let narrative = build_narrative(
            prediction,
            anchor_price,
            &points,
            expected_return,
            bar_volatility,
        );

        Some(ChartForecast {
            instrument: prediction.instrument.clone(),
            timeframe,
            generated_at: Utc::now(),
            anchor_price,
            anchor_time: last.timestamp,
            horizon_steps,
            horizon_minutes,
            bar_seconds,
            session,
            points,
            candles: candles_out,
            scenarios,
            expected_return,
            confidence: prediction.confidence_score,
            uncertainty: prediction.uncertainty_entropy,
            bar_volatility,
            signal: prediction.signal,
            probabilities: prediction.probabilities.clone(),
            model_version: prediction.model_version.clone(),
            narrative,
        })
    }

    /// Convert a horizon expressed in minutes into whole bars of `timeframe`.
    pub fn steps_for_horizon(timeframe: Timeframe, horizon_minutes: u32) -> u32 {
        let bar_minutes = (timeframe.bar_duration().num_seconds() / 60).max(1) as u32;
        (horizon_minutes / bar_minutes).clamp(1, 500)
    }
}

/// Standard deviation of per-bar log returns.
fn per_bar_volatility(candles: &[Candle]) -> f64 {
    let closes = candle_closes_to_f64(candles);
    let log_returns: Vec<f64> = closes
        .windows(2)
        .filter_map(|window| {
            if window[0] <= 0.0 || window[1] <= 0.0 {
                None
            } else {
                Some((window[1] / window[0]).ln())
            }
        })
        .collect();

    if log_returns.len() < 2 {
        return 0.0;
    }

    let mean = log_returns.iter().sum::<f64>() / log_returns.len() as f64;
    (log_returns
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / (log_returns.len() - 1) as f64)
        .sqrt()
}

fn build_scenarios(points: &[ForecastPoint], anchor_price: f64) -> Vec<ForecastScenario> {
    if points.is_empty() || anchor_price <= 0.0 {
        return Vec::new();
    }

    let extract = |selector: fn(&ForecastPoint) -> f64| -> Vec<f64> {
        points.iter().map(selector).collect::<Vec<f64>>()
    };

    vec![
        ("bullish", 0.05, extract(|point| point.upper_95)),
        ("base", 0.50, extract(|point| point.median)),
        ("bearish", 0.05, extract(|point| point.lower_95)),
    ]
    .into_iter()
    .map(|(key, probability, prices)| {
        let end_price = prices.last().copied().unwrap_or(anchor_price);
        ForecastScenario {
            key: key.to_string(),
            probability,
            total_return: (end_price - anchor_price) / anchor_price,
            end_price,
            prices,
        }
    })
    .collect()
}

fn build_narrative(
    prediction: &AiPrediction,
    anchor_price: f64,
    points: &[ForecastPoint],
    expected_return: f64,
    bar_volatility: f64,
) -> ForecastNarrative {
    let final_point = points.last();
    let median_end = final_point.map(|point| point.median).unwrap_or(anchor_price);
    let low_end = final_point
        .map(|point| point.lower_95)
        .unwrap_or(anchor_price);
    let high_end = final_point
        .map(|point| point.upper_95)
        .unwrap_or(anchor_price);
    let move_pct = expected_return * 100.0;
    let low_pct = (low_end - anchor_price) / anchor_price * 100.0;
    let high_pct = (high_end - anchor_price) / anchor_price * 100.0;
    let confidence_pct = prediction.confidence_score * 100.0;

    let (direction_en, direction_ja) = if expected_return > 0.004 {
        ("rise", "上昇")
    } else if expected_return < -0.004 {
        ("fall", "下落")
    } else {
        ("stay flat", "横ばい")
    };

    let summary_en = format!(
        "The model expects this market to {direction_en} about {move_pct:+.2}% \
         (around {median_end:.2}) by the end of the horizon, with {confidence_pct:.0}% confidence. \
         Realistically it lands between {low_pct:+.2}% and {high_pct:+.2}%."
    );
    let summary_ja = format!(
        "モデルはこの銘柄が予測期間の終わりまでに約{move_pct:+.2}%（約{median_end:.2}）\
         {direction_ja}すると予測しています（信頼度{confidence_pct:.0}%）。\
         現実的な範囲は{low_pct:+.2}%〜{high_pct:+.2}%です。"
    );

    let mut drivers_en = vec![
        format!(
            "Direction mix: up {:.0}% / flat {:.0}% / down {:.0}%.",
            prediction.probabilities.bullish * 100.0,
            prediction.probabilities.neutral * 100.0,
            prediction.probabilities.bearish * 100.0
        ),
        format!(
            "Typical move per bar is {:.2}%, so the shaded band widens over time.",
            bar_volatility * 100.0
        ),
        format!("Model in use: {}.", prediction.model_version),
    ];
    let mut drivers_ja = vec![
        format!(
            "方向の内訳: 上昇{:.0}% / 横ばい{:.0}% / 下落{:.0}%。",
            prediction.probabilities.bullish * 100.0,
            prediction.probabilities.neutral * 100.0,
            prediction.probabilities.bearish * 100.0
        ),
        format!(
            "1本あたりの平均的な値動きは{:.2}%です。そのため予測の幅は時間とともに広がります。",
            bar_volatility * 100.0
        ),
        format!("使用モデル: {}。", prediction.model_version),
    ];

    if !prediction.is_tradeable {
        drivers_en.push(
            "This forecast is not strong enough to act on: treat it as information only."
                .to_string(),
        );
        drivers_ja
            .push("この予測は売買判断に使えるほど強くありません。参考情報として扱ってください。".to_string());
    }

    // Stars reward confidence and punish a wide cone, because a confident call
    // with a huge error band is not actually informative.
    let band_width = (high_pct - low_pct).abs();
    let reliability_stars = if prediction.confidence_score >= 0.7 && band_width < 8.0 {
        3
    } else if prediction.confidence_score >= 0.55 && band_width < 16.0 {
        2
    } else if prediction.confidence_score >= 0.4 {
        1
    } else {
        0
    };

    ForecastNarrative {
        summary_en,
        summary_ja,
        drivers_en,
        drivers_ja,
        reliability_stars,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aureon_core::PredictionInterval;
    use chrono::TimeZone;
    use rust_decimal::Decimal;
    use uuid::Uuid;

    fn candles(count: i64, step: f64) -> Vec<Candle> {
        let now = Utc::now();
        (0..count)
            .map(|index| {
                let price = 100.0 + index as f64 * step;
                let decimal = Decimal::from_str_exact(&format!("{price:.4}")).unwrap();
                Candle {
                    timestamp: now + Duration::minutes(index * 5),
                    open: decimal,
                    high: decimal,
                    low: decimal,
                    close: decimal,
                    volume: Decimal::new(1_000, 0),
                }
            })
            .collect()
    }

    fn prediction(expected_return: f64, confidence: f64) -> AiPrediction {
        AiPrediction {
            id: Uuid::new_v4(),
            instrument: InstrumentId::new("BTCUSD", AssetClass::Crypto),
            generated_at: Utc::now(),
            horizon_minutes: 60,
            signal: SignalDirection::Buy,
            probabilities: DirectionalProbabilities {
                bullish: 0.6,
                neutral: 0.25,
                bearish: 0.15,
            },
            expected_return: Decimal::from_str_exact(&format!("{expected_return:.8}")).unwrap(),
            confidence_score: confidence,
            uncertainty_entropy: 0.3,
            interval: PredictionInterval {
                lower_bound: Decimal::ZERO,
                upper_bound: Decimal::ZERO,
                confidence_level: 0.95,
            },
            model_version: "baseline-v2".to_string(),
            is_tradeable: true,
        }
    }

    #[test]
    fn projects_requested_number_of_future_bars() {
        let forecast =
            ForecastEngine::project(
                &candles(40, 0.5),
                &prediction(0.02, 0.7),
                Timeframe::M5,
                12,
                SessionCalendar::Continuous,
            )
                .expect("forecast should build");

        assert_eq!(forecast.points.len(), 12);
        assert_eq!(forecast.candles.len(), 12);
        assert_eq!(forecast.points[0].step, 1);
    }

    #[test]
    fn future_timestamps_continue_the_series() {
        let history = candles(40, 0.5);
        let last = history.last().unwrap().timestamp;
        let forecast = ForecastEngine::project(
            &history,
            &prediction(0.01, 0.7),
            Timeframe::M5,
            3,
            SessionCalendar::Continuous,
        )
            .expect("forecast should build");

        assert_eq!(forecast.points[0].timestamp, last + Duration::minutes(5));
        assert_eq!(forecast.points[2].timestamp, last + Duration::minutes(15));
    }

    #[test]
    fn median_path_lands_on_the_predicted_return() {
        let history = candles(40, 0.5);
        let anchor = decimal_to_f64(&history.last().unwrap().close);
        let forecast = ForecastEngine::project(
            &history,
            &prediction(0.05, 0.7),
            Timeframe::M5,
            10,
            SessionCalendar::Continuous,
        )
            .expect("forecast should build");

        let realized = (forecast.points.last().unwrap().median - anchor) / anchor;
        assert!(
            (realized - 0.05).abs() < 1e-6,
            "median path ended at {realized} instead of the predicted 0.05"
        );
    }

    #[test]
    fn uncertainty_band_widens_with_time() {
        let forecast =
            ForecastEngine::project(
                &candles(40, 0.4),
                &prediction(0.01, 0.6),
                Timeframe::M5,
                10,
                SessionCalendar::Continuous,
            )
                .expect("forecast should build");

        let first = forecast.points.first().unwrap();
        let last = forecast.points.last().unwrap();
        let first_width = (first.upper_95 - first.lower_95) / first.median;
        let last_width = (last.upper_95 - last.lower_95) / last.median;

        assert!(
            last_width > first_width,
            "band did not widen: {first_width} -> {last_width}"
        );
    }

    #[test]
    fn bearish_prediction_projects_downward() {
        let history = candles(40, 0.5);
        let anchor = decimal_to_f64(&history.last().unwrap().close);
        let forecast = ForecastEngine::project(
            &history,
            &prediction(-0.03, 0.6),
            Timeframe::M5,
            8,
            SessionCalendar::Continuous,
        )
            .expect("forecast should build");

        assert!(forecast.points.last().unwrap().median < anchor);
    }

    #[test]
    fn refuses_to_forecast_without_enough_history() {
        assert!(
            ForecastEngine::project(
                &candles(3, 0.5),
                &prediction(0.01, 0.6),
                Timeframe::M5,
                5,
                SessionCalendar::Continuous,
            )
            .is_none()
        );
    }

    #[test]
    fn maps_horizon_minutes_onto_bars() {
        assert_eq!(ForecastEngine::steps_for_horizon(Timeframe::M5, 60), 12);
        assert_eq!(ForecastEngine::steps_for_horizon(Timeframe::H1, 240), 4);
        assert_eq!(ForecastEngine::steps_for_horizon(Timeframe::D1, 60), 1);
    }

    #[test]
    fn scenarios_bracket_the_median() {
        let forecast =
            ForecastEngine::project(
                &candles(40, 0.5),
                &prediction(0.01, 0.6),
                Timeframe::M5,
                6,
                SessionCalendar::Continuous,
            )
                .expect("forecast should build");

        let bullish = forecast
            .scenarios
            .iter()
            .find(|scenario| scenario.key == "bullish")
            .unwrap();
        let bearish = forecast
            .scenarios
            .iter()
            .find(|scenario| scenario.key == "bearish")
            .unwrap();

        assert!(bullish.end_price > bearish.end_price);
    }
    #[test]
    fn weekday_calendar_skips_weekends() {
        // Friday 2026-08-21, daily bars.
        let friday = chrono::Utc
            .with_ymd_and_hms(2026, 8, 21, 20, 0, 0)
            .single()
            .expect("fixed timestamp should be valid");
        let history = (0..30)
            .map(|index| {
                let price = 100.0 + index as f64 * 0.4;
                let decimal = Decimal::from_str_exact(&format!("{price:.4}")).unwrap();
                Candle {
                    timestamp: friday - Duration::days(29 - index),
                    open: decimal,
                    high: decimal,
                    low: decimal,
                    close: decimal,
                    volume: Decimal::new(1_000, 0),
                }
            })
            .collect::<Vec<_>>();

        let forecast = ForecastEngine::project(
            &history,
            &prediction(0.01, 0.6),
            Timeframe::D1,
            5,
            SessionCalendar::Weekdays,
        )
        .expect("forecast should build");

        for point in &forecast.points {
            assert!(
                !matches!(point.timestamp.weekday(), Weekday::Sat | Weekday::Sun),
                "forecast placed a bar on {}",
                point.timestamp
            );
        }
        // Friday + 1 trading day is Monday, not Saturday.
        assert_eq!(forecast.points[0].timestamp.weekday(), Weekday::Mon);
    }

    #[test]
    fn continuous_calendar_keeps_weekend_bars() {
        let saturday = chrono::Utc
            .with_ymd_and_hms(2026, 8, 21, 20, 0, 0)
            .single()
            .expect("fixed timestamp should be valid");
        let history = (0..30)
            .map(|index| {
                let price = 100.0 + index as f64 * 0.4;
                let decimal = Decimal::from_str_exact(&format!("{price:.4}")).unwrap();
                Candle {
                    timestamp: saturday - Duration::days(29 - index),
                    open: decimal,
                    high: decimal,
                    low: decimal,
                    close: decimal,
                    volume: Decimal::new(1_000, 0),
                }
            })
            .collect::<Vec<_>>();

        let forecast = ForecastEngine::project(
            &history,
            &prediction(0.01, 0.6),
            Timeframe::D1,
            3,
            SessionCalendar::Continuous,
        )
        .expect("forecast should build");

        // Crypto trades every day, so the next bar is simply the next day.
        assert_eq!(forecast.points[0].timestamp, saturday + Duration::days(1));
    }

    #[test]
    fn calendar_is_chosen_from_the_asset_class() {
        assert_eq!(
            SessionCalendar::for_asset_class(AssetClass::Crypto),
            SessionCalendar::Continuous
        );
        assert_eq!(
            SessionCalendar::for_asset_class(AssetClass::Stock),
            SessionCalendar::Weekdays
        );
    }
}
