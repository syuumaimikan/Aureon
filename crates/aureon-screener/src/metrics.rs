//! The figures a screen or a scan is evaluated against.
//!
//! Computed once per instrument, from its candles alone. Every field is
//! either scale-free (a ratio, a percentage, a bounded oscillator) or
//! explicitly named as a price, because a screener's whole job is comparing
//! instruments to each other and a raw ATR would rank a ¥90,000 stock above
//! a ¥300 one on every volatility screen regardless of how either behaved.

use aureon_core::{
    decimal_to_f64,
    indicators::{
        adx, atr, bollinger_bands, latest, macd, mfi, rsi, sma, volume_surge, PriceSource,
    },
    Candle,
};
use serde::{Deserialize, Serialize};

/// How much history a metric set needs before it means anything.
///
/// Below this the longer-window figures are undefined, and reporting the
/// short ones alone would let an instrument with thirty bars of history win a
/// momentum screen against one with three years.
pub const MINIMUM_BARS: usize = 60;

/// Everything a screen or a scan reads.
///
/// Fields that cannot be computed from the history available are `None`
/// rather than zero. A zero RSI is an extreme oversold reading; a missing one
/// is a different statement entirely, and conflating them puts freshly-listed
/// instruments at the top of every oversold screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstrumentMetrics {
    /// The most recent close.
    pub last_price: f64,
    /// Return over the last bar, as a fraction.
    pub change_1: Option<f64>,
    /// Return over the last five bars.
    pub change_5: Option<f64>,
    /// Return over the last twenty bars.
    pub change_20: Option<f64>,
    /// The last bar's volume.
    pub volume: f64,
    /// That volume as a multiple of the preceding twenty-bar average.
    pub relative_volume: Option<f64>,
    /// Annualised standard deviation of returns, as a fraction.
    pub volatility: Option<f64>,
    /// ATR as a fraction of price, so it compares across instruments.
    pub atr_percent: Option<f64>,
    pub rsi: Option<f64>,
    pub mfi: Option<f64>,
    /// Trend strength, direction-blind, 0–100.
    pub adx: Option<f64>,
    /// Distance from the 25-bar average, as a fraction.
    pub sma_distance: Option<f64>,
    /// Where the close sits across the Bollinger band: 0 at the lower edge,
    /// 1 at the upper, outside those on a breakout.
    pub band_position: Option<f64>,
    /// MACD histogram, normalised by price so it compares across instruments.
    pub macd_histogram: Option<f64>,
    /// The last bar's return measured in standard deviations of the
    /// preceding returns — how surprising today was, on its own terms.
    pub return_z_score: Option<f64>,
    /// How far below the highest close of the window the price now sits.
    pub drawdown: Option<f64>,
    /// How many bars everything above was computed from.
    pub observations: usize,
}

/// A field a screen criterion can name.
///
/// An enum rather than a string lookup so an unknown field is rejected when
/// the request is parsed, not silently treated as unmatched at evaluation
/// time — which would return an empty list and look like "nothing qualifies".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricField {
    LastPrice,
    Change1,
    Change5,
    Change20,
    Volume,
    RelativeVolume,
    Volatility,
    AtrPercent,
    Rsi,
    Mfi,
    Adx,
    SmaDistance,
    BandPosition,
    MacdHistogram,
    ReturnZScore,
    Drawdown,
}

impl MetricField {
    /// This field's value, or `None` when there was not enough history.
    pub fn of(&self, metrics: &InstrumentMetrics) -> Option<f64> {
        match self {
            Self::LastPrice => Some(metrics.last_price),
            Self::Change1 => metrics.change_1,
            Self::Change5 => metrics.change_5,
            Self::Change20 => metrics.change_20,
            Self::Volume => Some(metrics.volume),
            Self::RelativeVolume => metrics.relative_volume,
            Self::Volatility => metrics.volatility,
            Self::AtrPercent => metrics.atr_percent,
            Self::Rsi => metrics.rsi,
            Self::Mfi => metrics.mfi,
            Self::Adx => metrics.adx,
            Self::SmaDistance => metrics.sma_distance,
            Self::BandPosition => metrics.band_position,
            Self::MacdHistogram => metrics.macd_histogram,
            Self::ReturnZScore => metrics.return_z_score,
            Self::Drawdown => metrics.drawdown,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LastPrice => "last_price",
            Self::Change1 => "change_1",
            Self::Change5 => "change_5",
            Self::Change20 => "change_20",
            Self::Volume => "volume",
            Self::RelativeVolume => "relative_volume",
            Self::Volatility => "volatility",
            Self::AtrPercent => "atr_percent",
            Self::Rsi => "rsi",
            Self::Mfi => "mfi",
            Self::Adx => "adx",
            Self::SmaDistance => "sma_distance",
            Self::BandPosition => "band_position",
            Self::MacdHistogram => "macd_histogram",
            Self::ReturnZScore => "return_z_score",
            Self::Drawdown => "drawdown",
        }
    }

    /// Every field, so a client can build a menu without hard-coding one.
    pub fn all() -> [Self; 16] {
        [
            Self::LastPrice,
            Self::Change1,
            Self::Change5,
            Self::Change20,
            Self::Volume,
            Self::RelativeVolume,
            Self::Volatility,
            Self::AtrPercent,
            Self::Rsi,
            Self::Mfi,
            Self::Adx,
            Self::SmaDistance,
            Self::BandPosition,
            Self::MacdHistogram,
            Self::ReturnZScore,
            Self::Drawdown,
        ]
    }
}

impl std::str::FromStr for MetricField {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = value.trim().to_ascii_lowercase().replace('-', "_");
        Self::all()
            .into_iter()
            .find(|field| field.as_str() == normalized)
            .ok_or_else(|| format!("'{value}' is not a screenable field"))
    }
}

/// Compute every metric from one instrument's candles.
///
/// `periods_per_year` annualises the volatility. It is a parameter rather
/// than a constant because a daily series and an hourly one differ by a
/// factor of about forty in that figure, and hard-coding either would make
/// the other silently wrong.
pub fn compute_metrics(candles: &[Candle], periods_per_year: f64) -> Option<InstrumentMetrics> {
    if candles.is_empty() {
        return None;
    }

    let closes = PriceSource::Close.extract(candles);
    let last_price = *closes.last()?;
    let volume = decimal_to_f64(&candles.last()?.volume);

    let returns: Vec<f64> = closes
        .windows(2)
        .filter(|pair| pair[0].abs() > f64::EPSILON)
        .map(|pair| (pair[1] - pair[0]) / pair[0])
        .filter(|value| value.is_finite())
        .collect();

    let change_over = |bars: usize| -> Option<f64> {
        if closes.len() <= bars {
            return None;
        }
        let past = closes[closes.len() - 1 - bars];
        if past.abs() < f64::EPSILON {
            return None;
        }
        Some((last_price - past) / past)
    };

    // Annualised from the sample standard deviation of returns. Sample rather
    // than population here — unlike Bollinger, this is an estimate of an
    // unknown parameter, not a descriptive band.
    let volatility = if returns.len() >= 20 {
        let mean = returns.iter().sum::<f64>() / returns.len() as f64;
        let variance = returns
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / (returns.len() - 1) as f64;
        Some(variance.sqrt() * periods_per_year.max(1.0).sqrt())
    } else {
        None
    };

    // How surprising the last bar was, measured against the bars *before* it.
    // Including it in its own reference distribution would shrink the score
    // of exactly the moves this is meant to find.
    let return_z_score = if returns.len() >= 21 {
        let history = &returns[..returns.len() - 1];
        let mean = history.iter().sum::<f64>() / history.len() as f64;
        let variance = history
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / (history.len() - 1).max(1) as f64;
        let deviation = variance.sqrt();
        if deviation > f64::EPSILON {
            Some((returns[returns.len() - 1] - mean) / deviation)
        } else {
            None
        }
    } else {
        None
    };

    let atr_percent = latest(&atr(candles, 14)).and_then(|range| {
        if last_price.abs() < f64::EPSILON {
            None
        } else {
            Some(range / last_price)
        }
    });

    let sma_distance = latest(&sma(&closes, 25)).and_then(|average| {
        if average.abs() < f64::EPSILON {
            None
        } else {
            Some((last_price - average) / average)
        }
    });

    let bands = bollinger_bands(candles, 20, 2.0, PriceSource::Close);
    let band_position = bands.position_of(candles.len() - 1, last_price);

    // Divided by price so a ¥90,000 stock's histogram is comparable with a
    // ¥300 one's. Raw MACD is in price units and ranks purely by price level.
    let macd_histogram = latest(&macd(&closes, 12, 26, 9).histogram).and_then(|value| {
        if last_price.abs() < f64::EPSILON {
            None
        } else {
            Some(value / last_price)
        }
    });

    let peak = closes.iter().copied().fold(f64::MIN, f64::max);
    let drawdown = if peak > f64::EPSILON {
        Some((last_price - peak) / peak)
    } else {
        None
    };

    Some(InstrumentMetrics {
        last_price,
        change_1: change_over(1),
        change_5: change_over(5),
        change_20: change_over(20),
        volume,
        relative_volume: latest(&volume_surge(candles, 20)),
        volatility,
        atr_percent,
        rsi: latest(&rsi(&closes, 14)),
        mfi: latest(&mfi(candles, 14)),
        adx: latest(&adx(candles, 14).adx),
        sma_distance,
        band_position,
        macd_histogram,
        return_z_score,
        drawdown,
        observations: candles.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::{compute_metrics, MetricField, MINIMUM_BARS};
    use crate::test_support::{flat_series, ramp, spike_volume_on_last_bar};

    #[test]
    fn a_rising_series_reports_positive_change_over_every_window() {
        let metrics = compute_metrics(&ramp(120, 100.0, 1.0), 252.0).unwrap();
        assert!(metrics.change_1.unwrap() > 0.0);
        assert!(metrics.change_5.unwrap() > 0.0);
        assert!(metrics.change_20.unwrap() > 0.0);
        // And the longer window has to have moved further than the short one.
        assert!(metrics.change_20.unwrap() > metrics.change_5.unwrap());
    }

    #[test]
    fn a_short_history_leaves_the_long_windows_undefined_rather_than_zero() {
        // A zero would put a freshly-listed instrument in the middle of every
        // momentum screen instead of out of it.
        let metrics = compute_metrics(&ramp(10, 100.0, 1.0), 252.0).unwrap();
        assert!(metrics.change_1.is_some());
        assert_eq!(metrics.change_20, None);
        assert_eq!(metrics.rsi, None);
        assert_eq!(metrics.volatility, None);
    }

    #[test]
    fn an_empty_series_produces_no_metrics_at_all() {
        assert!(compute_metrics(&[], 252.0).is_none());
    }

    #[test]
    fn relative_volume_finds_a_spike_on_the_last_bar() {
        let metrics = compute_metrics(&spike_volume_on_last_bar(120, 5.0), 252.0).unwrap();
        assert!(metrics.relative_volume.unwrap() > 4.5);
    }

    #[test]
    fn atr_percent_is_comparable_across_price_levels() {
        // The reason the field is a percentage: a screener ranking on raw ATR
        // sorts by price level, not by how much anything actually moves.
        let cheap = compute_metrics(&ramp(120, 300.0, 3.0), 252.0).unwrap();
        let dear = compute_metrics(&ramp(120, 90_000.0, 900.0), 252.0).unwrap();
        let difference = (cheap.atr_percent.unwrap() - dear.atr_percent.unwrap()).abs();
        assert!(difference < 0.01, "{difference}");
    }

    #[test]
    fn volatility_is_annualised_by_the_figure_it_is_given() {
        // Two annualisers differing by a factor of four must produce figures
        // differing by two — the square root. Getting this wrong is silent.
        let candles = ramp(200, 100.0, 0.4);
        let daily = compute_metrics(&candles, 252.0)
            .unwrap()
            .volatility
            .unwrap();
        let quarterly = compute_metrics(&candles, 63.0).unwrap().volatility.unwrap();
        assert!((daily / quarterly - 2.0).abs() < 0.01);
    }

    #[test]
    fn a_flat_series_has_no_surprise_to_report() {
        // Zero variance in the reference window: the z-score is undefined,
        // not infinite, and not zero.
        assert_eq!(
            compute_metrics(&flat_series(120, 100.0), 252.0)
                .unwrap()
                .return_z_score,
            None
        );
    }

    #[test]
    fn a_large_move_scores_high_against_a_quiet_history() {
        let mut candles = ramp(120, 100.0, 0.05);
        // Move the last close 15% above the one before it.
        let previous = candles[candles.len() - 2].close;
        let last = candles.len() - 1;
        candles[last].close = previous * rust_decimal::Decimal::new(115, 2);
        candles[last].high = candles[last].close;

        let score = compute_metrics(&candles, 252.0)
            .unwrap()
            .return_z_score
            .unwrap();
        assert!(score > 5.0, "a 15% jump after quiet bars scored {score}");
    }

    #[test]
    fn drawdown_is_zero_at_a_new_high_and_negative_below_one() {
        let rising = compute_metrics(&ramp(120, 100.0, 1.0), 252.0).unwrap();
        assert!(rising.drawdown.unwrap().abs() < 1e-9);

        let falling = compute_metrics(&ramp(120, 220.0, -1.0), 252.0).unwrap();
        assert!(falling.drawdown.unwrap() < -0.4);
    }

    #[test]
    fn every_field_can_be_named_and_read_back() {
        // The contract the API's query parser depends on: a field name that
        // round-trips, and a reader that never panics on a partial metric set.
        let metrics = compute_metrics(&ramp(MINIMUM_BARS, 100.0, 0.5), 252.0).unwrap();
        for field in MetricField::all() {
            assert_eq!(
                field.as_str().parse::<MetricField>(),
                Ok(field),
                "{field:?} did not round-trip"
            );
            let _ = field.of(&metrics);
        }
    }

    #[test]
    fn an_unknown_field_is_rejected_rather_than_ignored() {
        // Silently ignoring it would return an empty result set, which reads
        // as "nothing qualifies" rather than as a typo.
        assert!("moon_phase".parse::<MetricField>().is_err());
        assert_eq!(
            "Relative-Volume".parse::<MetricField>().unwrap().as_str(),
            "relative_volume"
        );
    }
}
