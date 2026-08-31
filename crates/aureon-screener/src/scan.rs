//! Surfacing what is statistically unusual, without being asked.
//!
//! The screener answers a question. This answers the absence of one: given a
//! universe and today's bars, what stands out?
//!
//! Every signal is a *measurement*, and every one carries the number that
//! produced it. That is the difference between a scanner and a tip sheet. A
//! volume spike says trading was five times normal; it does not say the price
//! is going up, and it is a reason to go and read the news rather than a
//! conclusion. The thresholds below decide what counts as unusual — they are
//! not predictive claims, and the fact that they are conventional rather than
//! fitted is itself worth knowing.

use serde::{Deserialize, Serialize};

use crate::metrics::InstrumentMetrics;

/// What kind of unusual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    /// Volume far above its own recent average.
    UnusualVolume,
    /// Realised volatility far above the universe's.
    HighVolatility,
    /// A large, sustained move with trend strength behind it.
    StrongMomentum,
    /// A single bar far outside the instrument's own recent distribution.
    PriceAnomaly,
    /// Price outside its Bollinger band.
    BandBreakout,
    /// RSI at an extreme.
    OversoldExtreme,
    OverboughtExtreme,
    /// Price a long way below its own high for the window.
    DeepDrawdown,
    /// The instrument has stopped moving with the benchmark it usually
    /// tracks.
    CorrelationBreak,
}

impl SignalKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::UnusualVolume => "unusual_volume",
            Self::HighVolatility => "high_volatility",
            Self::StrongMomentum => "strong_momentum",
            Self::PriceAnomaly => "price_anomaly",
            Self::BandBreakout => "band_breakout",
            Self::OversoldExtreme => "oversold_extreme",
            Self::OverboughtExtreme => "overbought_extreme",
            Self::DeepDrawdown => "deep_drawdown",
            Self::CorrelationBreak => "correlation_break",
        }
    }
}

/// One observation about one instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanSignal {
    pub kind: SignalKind,
    /// 0–1, for ranking. Not a probability of anything.
    pub severity: f64,
    /// The figure that triggered it, so a reader can judge the signal rather
    /// than trust it.
    pub measurement: f64,
    /// What `measurement` is in — `"x average"`, `"σ"`, `"%"`.
    pub unit: &'static str,
}

/// The thresholds a scan runs against.
///
/// Exposed rather than hard-coded because "unusual" depends on the universe:
/// a 3× volume day is routine in small caps and remarkable in a mega cap.
/// The defaults are conventional starting points, not fitted values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanSettings {
    /// Relative volume above this is a spike.
    pub volume_multiple: f64,
    /// Absolute z-score above this is a price anomaly.
    pub anomaly_sigma: f64,
    /// Annualised volatility above this is high.
    pub volatility: f64,
    /// ADX above this counts as a real trend rather than drift.
    pub trend_strength: f64,
    /// A twenty-bar move of at least this size, combined with trend strength,
    /// is momentum.
    pub momentum_move: f64,
    /// RSI at or beyond these is an extreme.
    pub oversold: f64,
    pub overbought: f64,
    /// A drawdown deeper than this is worth surfacing.
    pub drawdown: f64,
    /// Correlation with the benchmark has to fall by at least this much,
    /// from a long-window figure of at least `correlation_floor`, to count as
    /// a break.
    pub correlation_drop: f64,
    pub correlation_floor: f64,
}

impl Default for ScanSettings {
    fn default() -> Self {
        Self {
            volume_multiple: 3.0,
            anomaly_sigma: 3.0,
            volatility: 0.60,
            trend_strength: 25.0,
            momentum_move: 0.12,
            oversold: 30.0,
            overbought: 70.0,
            drawdown: -0.25,
            correlation_drop: 0.45,
            correlation_floor: 0.45,
        }
    }
}

/// Every signal one instrument's metrics produce, strongest first.
///
/// `benchmark_correlation` is `(long_window, recent_window)` against whatever
/// index the caller considers this instrument's benchmark, or `None` when
/// there is no benchmark or not enough overlap to measure one.
pub fn scan(
    metrics: &InstrumentMetrics,
    settings: &ScanSettings,
    benchmark_correlation: Option<(f64, f64)>,
) -> Vec<ScanSignal> {
    let mut signals = Vec::new();

    // Severity is the excess over the threshold, saturating: twice the
    // trigger is severity 1. A raw ratio would let one absurd outlier — a
    // 400× volume day on a thinly-traded listing — dominate the whole board.
    let saturate = |value: f64, threshold: f64| ((value / threshold) - 1.0).clamp(0.0, 1.0);

    if let Some(relative) = metrics.relative_volume {
        if relative >= settings.volume_multiple {
            signals.push(ScanSignal {
                kind: SignalKind::UnusualVolume,
                severity: saturate(relative, settings.volume_multiple),
                measurement: relative,
                unit: "x average",
            });
        }
    }

    if let Some(score) = metrics.return_z_score {
        if score.abs() >= settings.anomaly_sigma {
            signals.push(ScanSignal {
                kind: SignalKind::PriceAnomaly,
                severity: saturate(score.abs(), settings.anomaly_sigma),
                measurement: score,
                unit: "σ",
            });
        }
    }

    if let Some(volatility) = metrics.volatility {
        if volatility >= settings.volatility {
            signals.push(ScanSignal {
                kind: SignalKind::HighVolatility,
                severity: saturate(volatility, settings.volatility),
                measurement: volatility,
                unit: "annualised",
            });
        }
    }

    // Momentum needs both a move and a trend behind it. A 12% gain made
    // entirely in one gap and then given back is not momentum, and ADX is
    // what separates the two.
    if let (Some(move_size), Some(strength)) = (metrics.change_20, metrics.adx) {
        if move_size.abs() >= settings.momentum_move && strength >= settings.trend_strength {
            signals.push(ScanSignal {
                kind: SignalKind::StrongMomentum,
                severity: saturate(move_size.abs(), settings.momentum_move)
                    .max(saturate(strength, settings.trend_strength))
                    .clamp(0.0, 1.0),
                measurement: move_size,
                unit: "20-bar return",
            });
        }
    }

    if let Some(position) = metrics.band_position {
        if !(0.0..=1.0).contains(&position) {
            // How far outside, in band-widths.
            let excess = if position > 1.0 {
                position - 1.0
            } else {
                -position
            };
            signals.push(ScanSignal {
                kind: SignalKind::BandBreakout,
                severity: (excess / 0.5).clamp(0.0, 1.0),
                measurement: position,
                unit: "band position",
            });
        }
    }

    if let Some(rsi) = metrics.rsi {
        if rsi <= settings.oversold {
            signals.push(ScanSignal {
                kind: SignalKind::OversoldExtreme,
                // Distance into the zone, scaled by how much of it is left.
                severity: ((settings.oversold - rsi) / settings.oversold.max(1.0)).clamp(0.0, 1.0),
                measurement: rsi,
                unit: "RSI",
            });
        } else if rsi >= settings.overbought {
            signals.push(ScanSignal {
                kind: SignalKind::OverboughtExtreme,
                severity: ((rsi - settings.overbought) / (100.0 - settings.overbought).max(1.0))
                    .clamp(0.0, 1.0),
                measurement: rsi,
                unit: "RSI",
            });
        }
    }

    if let Some(drawdown) = metrics.drawdown {
        if drawdown <= settings.drawdown {
            signals.push(ScanSignal {
                kind: SignalKind::DeepDrawdown,
                severity: saturate(drawdown.abs(), settings.drawdown.abs()),
                measurement: drawdown,
                unit: "from high",
            });
        }
    }

    // A break is only meaningful where there was a relationship to break.
    // Something that has never tracked the index has not decoupled from it.
    if let Some((long_window, recent)) = benchmark_correlation {
        let drop = long_window - recent;
        if long_window >= settings.correlation_floor && drop >= settings.correlation_drop {
            signals.push(ScanSignal {
                kind: SignalKind::CorrelationBreak,
                severity: (drop / settings.correlation_drop - 1.0)
                    .clamp(0.0, 1.0)
                    .max(0.05),
                measurement: recent,
                unit: "recent correlation",
            });
        }
    }

    signals.sort_by(|left, right| {
        right
            .severity
            .partial_cmp(&left.severity)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    signals
}

/// Pearson correlation between two return series, over their common tail.
///
/// Returns `None` rather than zero when there is not enough overlap. Zero
/// would read as "moves independently", which is a finding; not enough data
/// is not.
pub fn correlation(left: &[f64], right: &[f64], window: usize) -> Option<f64> {
    let window = window.min(left.len()).min(right.len());
    if window < 10 {
        return None;
    }

    let left = &left[left.len() - window..];
    let right = &right[right.len() - window..];

    let left_mean = left.iter().sum::<f64>() / window as f64;
    let right_mean = right.iter().sum::<f64>() / window as f64;

    let mut covariance = 0.0;
    let mut left_variance = 0.0;
    let mut right_variance = 0.0;
    for index in 0..window {
        let left_delta = left[index] - left_mean;
        let right_delta = right[index] - right_mean;
        covariance += left_delta * right_delta;
        left_variance += left_delta * left_delta;
        right_variance += right_delta * right_delta;
    }

    let denominator = (left_variance * right_variance).sqrt();
    if denominator < f64::EPSILON {
        // One of the series never moved; correlation is undefined, not zero.
        return None;
    }
    Some((covariance / denominator).clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::{correlation, scan, ScanSettings, SignalKind};
    use crate::metrics::{compute_metrics, InstrumentMetrics};
    use crate::test_support::{flat_series, ramp, spike_volume_on_last_bar};

    fn quiet() -> InstrumentMetrics {
        compute_metrics(&flat_series(150, 100.0), 252.0).unwrap()
    }

    #[test]
    fn a_quiet_instrument_produces_no_signals() {
        // The property that makes a scanner usable: it must be silent by
        // default, or every instrument appears on the board every day.
        let signals = scan(&quiet(), &ScanSettings::default(), None);
        assert!(signals.is_empty(), "{signals:?}");
    }

    #[test]
    fn a_volume_spike_is_reported_with_the_multiple_that_caused_it() {
        let metrics = compute_metrics(&spike_volume_on_last_bar(150, 6.0), 252.0).unwrap();
        let signals = scan(&metrics, &ScanSettings::default(), None);

        let volume = signals
            .iter()
            .find(|signal| signal.kind == SignalKind::UnusualVolume)
            .expect("a 6x volume day should be surfaced");
        assert!(volume.measurement > 5.0);
        assert_eq!(volume.unit, "x average");
    }

    #[test]
    fn severity_saturates_so_one_outlier_cannot_own_the_board() {
        // A 400x volume day on a thin listing must not rank above everything
        // else forever; twice the threshold is already the maximum.
        let big = compute_metrics(&spike_volume_on_last_bar(150, 400.0), 252.0).unwrap();
        let moderate = compute_metrics(&spike_volume_on_last_bar(150, 6.0), 252.0).unwrap();

        let severity_of = |metrics: &InstrumentMetrics| {
            scan(metrics, &ScanSettings::default(), None)
                .into_iter()
                .find(|signal| signal.kind == SignalKind::UnusualVolume)
                .unwrap()
                .severity
        };

        assert_eq!(severity_of(&big), 1.0);
        assert!(severity_of(&moderate) <= 1.0);
    }

    #[test]
    fn a_sustained_rally_reads_as_momentum() {
        // Deliberately short: a linear ramp's *percentage* return over twenty
        // bars shrinks as the base grows, so a long one drifts back under the
        // threshold even though the trend never changed.
        let metrics = compute_metrics(&ramp(70, 100.0, 1.5), 252.0).unwrap();
        let signals = scan(&metrics, &ScanSettings::default(), None);
        assert!(signals
            .iter()
            .any(|signal| signal.kind == SignalKind::StrongMomentum));
    }

    #[test]
    fn a_big_move_without_trend_strength_is_not_momentum() {
        // The distinction the ADX condition exists to draw: a 12% move made
        // in one bar and given back is not a trend.
        let mut metrics = quiet();
        metrics.change_20 = Some(0.20);
        metrics.adx = Some(9.0);

        let signals = scan(&metrics, &ScanSettings::default(), None);
        assert!(!signals
            .iter()
            .any(|signal| signal.kind == SignalKind::StrongMomentum));
    }

    #[test]
    fn rsi_extremes_are_reported_on_the_correct_side() {
        let mut metrics = quiet();

        metrics.rsi = Some(18.0);
        assert_eq!(
            scan(&metrics, &ScanSettings::default(), None)[0].kind,
            SignalKind::OversoldExtreme
        );

        metrics.rsi = Some(88.0);
        assert_eq!(
            scan(&metrics, &ScanSettings::default(), None)[0].kind,
            SignalKind::OverboughtExtreme
        );
    }

    #[test]
    fn signals_come_back_strongest_first() {
        let mut metrics = quiet();
        metrics.relative_volume = Some(3.2); // just over the line
        metrics.rsi = Some(2.0); // far into the zone

        let signals = scan(&metrics, &ScanSettings::default(), None);
        assert!(signals.len() >= 2);
        for pair in signals.windows(2) {
            assert!(pair[0].severity >= pair[1].severity);
        }
    }

    #[test]
    fn a_correlation_break_needs_a_relationship_to_break() {
        let settings = ScanSettings::default();
        let metrics = quiet();

        // Was tightly coupled, now is not: a break.
        let broken = scan(&metrics, &settings, Some((0.88, 0.10)));
        assert!(broken
            .iter()
            .any(|signal| signal.kind == SignalKind::CorrelationBreak));

        // Never tracked the index at all: nothing has changed.
        let never = scan(&metrics, &settings, Some((0.05, -0.40)));
        assert!(!never
            .iter()
            .any(|signal| signal.kind == SignalKind::CorrelationBreak));

        // Still tracking: no break.
        let intact = scan(&metrics, &settings, Some((0.88, 0.85)));
        assert!(!intact
            .iter()
            .any(|signal| signal.kind == SignalKind::CorrelationBreak));
    }

    #[test]
    fn thresholds_are_settings_rather_than_constants() {
        // A 3x volume day is routine in small caps and remarkable in a mega
        // cap, so the caller has to be able to move the line.
        let metrics = compute_metrics(&spike_volume_on_last_bar(150, 4.0), 252.0).unwrap();

        let strict = ScanSettings {
            volume_multiple: 20.0,
            ..Default::default()
        };
        assert!(!scan(&metrics, &strict, None)
            .iter()
            .any(|signal| signal.kind == SignalKind::UnusualVolume));

        let loose = ScanSettings {
            volume_multiple: 2.0,
            ..Default::default()
        };
        assert!(scan(&metrics, &loose, None)
            .iter()
            .any(|signal| signal.kind == SignalKind::UnusualVolume));
    }

    #[test]
    fn correlation_is_one_for_identical_series_and_minus_one_for_mirrored() {
        let series: Vec<f64> = (0..60).map(|index| (index as f64 * 0.4).sin()).collect();
        let mirrored: Vec<f64> = series.iter().map(|value| -value).collect();

        assert!((correlation(&series, &series, 60).unwrap() - 1.0).abs() < 1e-9);
        assert!((correlation(&series, &mirrored, 60).unwrap() + 1.0).abs() < 1e-9);
    }

    #[test]
    fn correlation_declines_to_answer_rather_than_reporting_zero() {
        // Zero reads as "moves independently", which is a finding. Too little
        // data is not a finding.
        let short = vec![0.01, -0.02, 0.03];
        assert_eq!(correlation(&short, &short, 3), None);

        let flat = vec![0.0; 60];
        let moving: Vec<f64> = (0..60).map(|index| index as f64 * 0.01).collect();
        assert_eq!(correlation(&flat, &moving, 60), None);
    }

    #[test]
    fn correlation_uses_the_common_tail_of_two_unequal_series() {
        let long: Vec<f64> = (0..200).map(|index| (index as f64 * 0.3).sin()).collect();
        let short = long[140..].to_vec();
        // Both tails are the same numbers, so the answer must be 1.
        let value = correlation(&long, &short, 60).unwrap();
        assert!((value - 1.0).abs() < 1e-9, "{value}");
    }
}
