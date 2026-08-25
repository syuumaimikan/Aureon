//! Deciding when a market move is worth interrupting someone for.
//!
//! The detector is a pure function of the account's thresholds and a market
//! snapshot, so what triggers a notification is testable rather than emergent.
//!
//! Two rules shape the design:
//!
//! * **A forecast the model does not stand behind never becomes a
//!   notification.** A large predicted move at low confidence is noise, and
//!   pushing it to a phone would train the user to ignore the ones that matter.
//! * **Cooldowns are per instrument and per kind.** Without them a single
//!   volatile session produces a notification on every poll, which is
//!   indistinguishable from spam.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{AlertSettings, InstrumentRef};

/// What kind of event fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    /// Price has already risen sharply.
    PriceSurge,
    /// Price has already fallen sharply.
    PriceDrop,
    /// The model expects a sharp rise.
    ForecastBullish,
    /// The model expects a sharp fall.
    ForecastBearish,
}

impl AlertKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PriceSurge => "price_surge",
            Self::PriceDrop => "price_drop",
            Self::ForecastBullish => "forecast_bullish",
            Self::ForecastBearish => "forecast_bearish",
        }
    }

    /// Whether this is about something that already happened.
    pub fn is_realised(&self) -> bool {
        matches!(self, Self::PriceSurge | Self::PriceDrop)
    }
}

/// How loudly to present an alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Notable,
    Urgent,
}

/// A raised notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    pub id: Uuid,
    pub account_id: Uuid,
    pub instrument: InstrumentRef,
    pub kind: AlertKind,
    pub severity: Severity,
    pub triggered_at: DateTime<Utc>,
    /// The move that fired it, as a fraction. Signed.
    pub change: f64,
    pub price: f64,
    /// Model confidence, for forecast alerts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    pub title_en: String,
    pub title_ja: String,
    pub body_en: String,
    pub body_ja: String,
    /// True once the user has seen it.
    #[serde(default)]
    pub read: bool,
}

/// What the detector is shown about one instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarketSnapshot {
    pub price: f64,
    /// Realised change over the account's lookback, as a signed fraction.
    pub change_over_lookback: f64,
    /// The model's expected return over its horizon, when one is available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast_return: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast_confidence: Option<f64>,
    /// Display name, so an alert can say "Toyota" rather than "7203".
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub display_name_ja: String,
}

pub struct AlertDetector;

impl AlertDetector {
    /// Decide whether `snapshot` warrants an alert.
    ///
    /// `last_alert_at` is the last time this instrument fired *this kind* of
    /// alert, used to apply the cooldown.
    pub fn detect(
        account_id: Uuid,
        instrument: &InstrumentRef,
        settings: &AlertSettings,
        snapshot: &MarketSnapshot,
        last_alert_at: impl Fn(AlertKind) -> Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let cooldown = Duration::minutes(i64::from(settings.cooldown_minutes));

        let within_cooldown = |kind: AlertKind| {
            last_alert_at(kind)
                .map(|last| now - last < cooldown)
                .unwrap_or(false)
        };

        // --- What already happened. ---------------------------------------
        if settings.notify_on_price_move
            && snapshot.change_over_lookback.abs() >= settings.price_move_threshold
        {
            let kind = if snapshot.change_over_lookback > 0.0 {
                AlertKind::PriceSurge
            } else {
                AlertKind::PriceDrop
            };

            if !within_cooldown(kind) {
                alerts.push(build_alert(
                    account_id,
                    instrument,
                    kind,
                    snapshot,
                    snapshot.change_over_lookback,
                    None,
                    settings.lookback_bars,
                    now,
                ));
            }
        }

        // --- What the model expects. --------------------------------------
        if settings.notify_on_forecast {
            if let (Some(expected), Some(confidence)) =
                (snapshot.forecast_return, snapshot.forecast_confidence)
            {
                // A big number the model does not stand behind is noise, and
                // pushing it would teach the user to ignore the real ones.
                let trusted = confidence >= settings.min_forecast_confidence;
                let large = expected.abs() >= settings.forecast_move_threshold;

                if trusted && large {
                    let kind = if expected > 0.0 {
                        AlertKind::ForecastBullish
                    } else {
                        AlertKind::ForecastBearish
                    };

                    if !within_cooldown(kind) {
                        alerts.push(build_alert(
                            account_id,
                            instrument,
                            kind,
                            snapshot,
                            expected,
                            Some(confidence),
                            settings.lookback_bars,
                            now,
                        ));
                    }
                }
            }
        }

        alerts
    }
}

/// How far past the threshold a move has to be before it is urgent.
fn severity_for(change: f64, threshold: f64) -> Severity {
    let ratio = if threshold > 0.0 {
        change.abs() / threshold
    } else {
        0.0
    };
    if ratio >= 2.5 {
        Severity::Urgent
    } else if ratio >= 1.5 {
        Severity::Notable
    } else {
        Severity::Info
    }
}

#[allow(clippy::too_many_arguments)]
fn build_alert(
    account_id: Uuid,
    instrument: &InstrumentRef,
    kind: AlertKind,
    snapshot: &MarketSnapshot,
    change: f64,
    confidence: Option<f64>,
    lookback_bars: u32,
    now: DateTime<Utc>,
) -> Alert {
    let name_en = if snapshot.display_name.trim().is_empty() {
        instrument.symbol.clone()
    } else {
        snapshot.display_name.clone()
    };
    let name_ja = if snapshot.display_name_ja.trim().is_empty() {
        name_en.clone()
    } else {
        snapshot.display_name_ja.clone()
    };

    let percent = change * 100.0;
    let signed = format!("{percent:+.2}%");

    let (title_en, title_ja, body_en, body_ja) = match kind {
        AlertKind::PriceSurge => (
            format!("{name_en} is up {signed}"),
            format!("{name_ja} が {signed} 上昇"),
            format!(
                "{name_en} ({}) rose {signed} over the last {lookback_bars} bars, now {:.2}.",
                instrument.symbol, snapshot.price
            ),
            format!(
                "{name_ja}（{}）は直近{lookback_bars}本で{signed}上昇し、現在{:.2}です。",
                instrument.symbol, snapshot.price
            ),
        ),
        AlertKind::PriceDrop => (
            format!("{name_en} is down {signed}"),
            format!("{name_ja} が {signed} 下落"),
            format!(
                "{name_en} ({}) fell {signed} over the last {lookback_bars} bars, now {:.2}.",
                instrument.symbol, snapshot.price
            ),
            format!(
                "{name_ja}（{}）は直近{lookback_bars}本で{signed}下落し、現在{:.2}です。",
                instrument.symbol, snapshot.price
            ),
        ),
        AlertKind::ForecastBullish => (
            format!("{name_en} may rise {signed}"),
            format!("{name_ja} は {signed} 上昇の予測"),
            format!(
                "The model expects {name_en} ({}) to rise about {signed}, with {:.0}% \
                 confidence. A forecast is not a promise.",
                instrument.symbol,
                confidence.unwrap_or(0.0) * 100.0
            ),
            format!(
                "モデルは{name_ja}（{}）が約{signed}上昇すると予測しています（信頼度{:.0}%）。\
                 予測であり確約ではありません。",
                instrument.symbol,
                confidence.unwrap_or(0.0) * 100.0
            ),
        ),
        AlertKind::ForecastBearish => (
            format!("{name_en} may fall {signed}"),
            format!("{name_ja} は {signed} 下落の予測"),
            format!(
                "The model expects {name_en} ({}) to fall about {signed}, with {:.0}% \
                 confidence. A forecast is not a promise.",
                instrument.symbol,
                confidence.unwrap_or(0.0) * 100.0
            ),
            format!(
                "モデルは{name_ja}（{}）が約{signed}下落すると予測しています（信頼度{:.0}%）。\
                 予測であり確約ではありません。",
                instrument.symbol,
                confidence.unwrap_or(0.0) * 100.0
            ),
        ),
    };

    Alert {
        id: Uuid::new_v4(),
        account_id,
        instrument: instrument.clone(),
        kind,
        // Realised moves are graded against a lower bar than forecasts, since
        // one already happened and the other might not.
        severity: severity_for(change, if kind.is_realised() { 0.05 } else { 0.03 }),
        triggered_at: now,
        change,
        price: snapshot.price,
        confidence,
        title_en,
        title_ja,
        body_en,
        body_ja,
        read: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instrument() -> InstrumentRef {
        InstrumentRef::new("7203", "stock", Some("TSE"))
    }

    fn snapshot(change: f64) -> MarketSnapshot {
        MarketSnapshot {
            price: 3_000.0,
            change_over_lookback: change,
            forecast_return: None,
            forecast_confidence: None,
            display_name: "Toyota Motor".to_string(),
            display_name_ja: "トヨタ自動車".to_string(),
        }
    }

    fn detect(settings: &AlertSettings, snapshot: &MarketSnapshot) -> Vec<Alert> {
        AlertDetector::detect(
            Uuid::new_v4(),
            &instrument(),
            settings,
            snapshot,
            |_| None,
            Utc::now(),
        )
    }

    #[test]
    fn a_large_rise_fires_a_surge_alert() {
        let alerts = detect(&AlertSettings::default(), &snapshot(0.08));
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kind, AlertKind::PriceSurge);
        assert!(
            alerts[0].title_en.contains("+8.00%"),
            "{}",
            alerts[0].title_en
        );
    }

    #[test]
    fn a_large_fall_fires_a_drop_alert() {
        let alerts = detect(&AlertSettings::default(), &snapshot(-0.09));
        assert_eq!(alerts[0].kind, AlertKind::PriceDrop);
        assert!(
            alerts[0].title_ja.contains("下落"),
            "{}",
            alerts[0].title_ja
        );
    }

    #[test]
    fn a_small_move_fires_nothing() {
        assert!(detect(&AlertSettings::default(), &snapshot(0.01)).is_empty());
    }

    #[test]
    fn a_move_exactly_at_the_threshold_fires() {
        let settings = AlertSettings::default();
        let alerts = detect(&settings, &snapshot(settings.price_move_threshold));
        assert_eq!(alerts.len(), 1);
    }

    #[test]
    fn a_confident_forecast_fires() {
        let mut snap = snapshot(0.0);
        snap.forecast_return = Some(0.06);
        snap.forecast_confidence = Some(0.75);

        let alerts = detect(&AlertSettings::default(), &snap);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kind, AlertKind::ForecastBullish);
        assert_eq!(alerts[0].confidence, Some(0.75));
    }

    #[test]
    fn a_large_but_unconfident_forecast_fires_nothing() {
        // The rule that keeps notifications worth reading.
        let mut snap = snapshot(0.0);
        snap.forecast_return = Some(0.35);
        snap.forecast_confidence = Some(0.2);

        assert!(
            detect(&AlertSettings::default(), &snap).is_empty(),
            "a forecast the model does not stand behind must not interrupt anyone"
        );
    }

    #[test]
    fn a_confident_but_small_forecast_fires_nothing() {
        let mut snap = snapshot(0.0);
        snap.forecast_return = Some(0.002);
        snap.forecast_confidence = Some(0.95);
        assert!(detect(&AlertSettings::default(), &snap).is_empty());
    }

    #[test]
    fn a_forecast_without_a_confidence_fires_nothing() {
        let mut snap = snapshot(0.0);
        snap.forecast_return = Some(0.2);
        snap.forecast_confidence = None;
        assert!(detect(&AlertSettings::default(), &snap).is_empty());
    }

    #[test]
    fn a_bearish_forecast_fires_its_own_kind() {
        let mut snap = snapshot(0.0);
        snap.forecast_return = Some(-0.07);
        snap.forecast_confidence = Some(0.8);

        let alerts = detect(&AlertSettings::default(), &snap);
        assert_eq!(alerts[0].kind, AlertKind::ForecastBearish);
    }

    #[test]
    fn a_realised_move_and_a_forecast_can_both_fire() {
        let mut snap = snapshot(0.09);
        snap.forecast_return = Some(0.06);
        snap.forecast_confidence = Some(0.8);

        let alerts = detect(&AlertSettings::default(), &snap);
        assert_eq!(alerts.len(), 2);
    }

    #[test]
    fn the_cooldown_suppresses_a_repeat() {
        // Without this a volatile session notifies on every poll.
        let settings = AlertSettings::default();
        let recent = Utc::now() - Duration::minutes(5);

        let alerts = AlertDetector::detect(
            Uuid::new_v4(),
            &instrument(),
            &settings,
            &snapshot(0.08),
            |kind| (kind == AlertKind::PriceSurge).then_some(recent),
            Utc::now(),
        );
        assert!(alerts.is_empty());
    }

    #[test]
    fn the_cooldown_expires() {
        let settings = AlertSettings::default();
        let old = Utc::now() - Duration::minutes(i64::from(settings.cooldown_minutes) + 1);

        let alerts = AlertDetector::detect(
            Uuid::new_v4(),
            &instrument(),
            &settings,
            &snapshot(0.08),
            |_| Some(old),
            Utc::now(),
        );
        assert_eq!(alerts.len(), 1);
    }

    #[test]
    fn the_cooldown_is_per_kind() {
        // A recent surge alert must not mute a bearish forecast.
        let settings = AlertSettings::default();
        let mut snap = snapshot(0.09);
        snap.forecast_return = Some(-0.07);
        snap.forecast_confidence = Some(0.8);

        let alerts = AlertDetector::detect(
            Uuid::new_v4(),
            &instrument(),
            &settings,
            &snap,
            |kind| (kind == AlertKind::PriceSurge).then_some(Utc::now()),
            Utc::now(),
        );

        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kind, AlertKind::ForecastBearish);
    }

    #[test]
    fn each_switch_disables_its_own_family() {
        let mut snap = snapshot(0.09);
        snap.forecast_return = Some(0.07);
        snap.forecast_confidence = Some(0.8);

        let settings = AlertSettings {
            notify_on_price_move: false,
            ..AlertSettings::default()
        };
        let alerts = detect(&settings, &snap);
        assert!(alerts.iter().all(|alert| !alert.kind.is_realised()));

        let settings = AlertSettings {
            notify_on_forecast: false,
            ..AlertSettings::default()
        };
        let alerts = detect(&settings, &snap);
        assert!(alerts.iter().all(|alert| alert.kind.is_realised()));
    }

    #[test]
    fn severity_rises_with_the_size_of_the_move() {
        let modest = detect(&AlertSettings::default(), &snapshot(0.055));
        let large = detect(&AlertSettings::default(), &snapshot(0.30));

        assert_eq!(modest[0].severity, Severity::Info);
        assert_eq!(large[0].severity, Severity::Urgent);
        assert!(large[0].severity > modest[0].severity);
    }

    #[test]
    fn alerts_are_written_in_both_languages() {
        let mut snap = snapshot(0.09);
        snap.forecast_return = Some(-0.07);
        snap.forecast_confidence = Some(0.8);

        for alert in detect(&AlertSettings::default(), &snap) {
            assert!(!alert.title_en.trim().is_empty());
            assert!(!alert.title_ja.trim().is_empty());
            assert!(!alert.body_en.trim().is_empty());
            assert!(!alert.body_ja.trim().is_empty());
        }
    }

    #[test]
    fn a_forecast_alert_says_it_is_not_a_promise() {
        let mut snap = snapshot(0.0);
        snap.forecast_return = Some(0.08);
        snap.forecast_confidence = Some(0.9);

        let alerts = detect(&AlertSettings::default(), &snap);
        assert!(
            alerts[0].body_en.contains("not a promise"),
            "{}",
            alerts[0].body_en
        );
        assert!(alerts[0].body_ja.contains("確約ではありません"));
    }

    #[test]
    fn an_alert_falls_back_to_the_symbol_without_a_display_name() {
        let mut snap = snapshot(0.09);
        snap.display_name = String::new();
        snap.display_name_ja = String::new();

        let alerts = detect(&AlertSettings::default(), &snap);
        assert!(
            alerts[0].title_en.contains("7203"),
            "{}",
            alerts[0].title_en
        );
    }

    #[test]
    fn alerts_start_unread_and_round_trip() {
        let alert = detect(&AlertSettings::default(), &snapshot(0.09)).remove(0);
        assert!(!alert.read);

        let json = serde_json::to_string(&alert).unwrap();
        let restored: Alert = serde_json::from_str(&json).unwrap();
        assert_eq!(alert, restored);
    }
}
