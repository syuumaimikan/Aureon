//! How realistically a demo order fills.
//!
//! # Why instant fills are a lie worth offering anyway
//!
//! An order that fills the instant you click it, at the price you were
//! looking at, teaches a habit that costs money in a real account. There is
//! no queue, no latency, no chance the price moved while the message was in
//! flight, and no closed market.
//!
//! But instant fills are also what makes a demo usable for *learning the
//! interface* rather than learning the market — and refusing to fill an order
//! at 3am because Tokyo is shut makes a demo useless for someone trying
//! things out on a Sunday.
//!
//! So it is a choice, made explicitly, and the mode is shown wherever a fill
//! is reported. What must never happen is a demo that quietly fills like a
//! simulation while presenting itself as realistic.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// How a demo order reaches the book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    /// Fills immediately at the price on screen. Useful for learning the
    /// interface; teaches nothing about execution.
    #[default]
    Instant,
    /// Fills after a delay, at whatever the price is by then, and only while
    /// the exchange is open.
    Realistic,
}

impl ExecutionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Instant => "instant",
            Self::Realistic => "realistic",
        }
    }

    pub fn is_realistic(self) -> bool {
        matches!(self, Self::Realistic)
    }
}

impl std::str::FromStr for ExecutionMode {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value.trim().to_lowercase().as_str() {
            "instant" | "immediate" => Ok(Self::Instant),
            "realistic" | "real" | "delayed" => Ok(Self::Realistic),
            other => Err(format!("'{other}' is not an execution mode")),
        }
    }
}

/// How long a realistic order waits before it fills.
///
/// A retail market order reaches an exchange in well under a second, but the
/// point here is not to model the wire — it is to make it impossible to react
/// to a price you have already seen. A few seconds is long enough that the
/// price will usually have moved, which is the lesson.
pub const DEFAULT_LATENCY_SECONDS: i64 = 5;

/// The longest a demo order may sit before filling.
///
/// Bounded because an order that waits forever is indistinguishable from one
/// that was lost, and a user watching a pending row learns nothing from it.
pub const MAX_LATENCY_SECONDS: i64 = 300;

/// An order that has been accepted but has not filled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingOrder {
    pub id: String,
    pub symbol: String,
    pub asset_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
    /// `buy` or `sell`.
    pub side: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notional: Option<f64>,
    /// The price on screen when the order was placed.
    ///
    /// Kept so the fill can be compared against it — the gap between the two
    /// is the whole thing this mode exists to show.
    pub reference_price: f64,
    pub placed_at: DateTime<Utc>,
    /// The earliest it may fill.
    pub eligible_at: DateTime<Utc>,
}

impl PendingOrder {
    /// Whether enough time has passed.
    ///
    /// Being eligible is not the same as filling: the market also has to be
    /// open, which the caller checks because only it knows the calendar.
    pub fn is_eligible(&self, now: DateTime<Utc>) -> bool {
        now >= self.eligible_at
    }

    /// How much longer, in whole seconds. Zero once eligible.
    pub fn seconds_remaining(&self, now: DateTime<Utc>) -> i64 {
        (self.eligible_at - now).num_seconds().max(0)
    }
}

/// What happened to an order when it was placed.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Placement {
    /// Filled straight away.
    Filled,
    /// Accepted and waiting.
    Pending {
        order: Box<PendingOrder>,
        /// Why it is waiting, so the row is not a mystery.
        reason: String,
    },
}

/// Decide what to do with an order in a given mode.
///
/// `market_open` is passed in rather than computed here: the calendar lives
/// in `aureon_core` and depends on the instrument, and duplicating that
/// judgement would let the two disagree about whether Tokyo is trading.
pub fn place(
    mode: ExecutionMode,
    market_open: bool,
    latency_seconds: i64,
    now: DateTime<Utc>,
    build: impl FnOnce(DateTime<Utc>) -> PendingOrder,
) -> Placement {
    if !mode.is_realistic() {
        // Instant mode ignores the calendar too. A demo that refuses to fill
        // on a Sunday is useless to someone trying the interface out on a
        // Sunday, and that is the mode's entire purpose.
        return Placement::Filled;
    }

    let latency = latency_seconds.clamp(1, MAX_LATENCY_SECONDS);
    let eligible = now + Duration::seconds(latency);
    let order = build(eligible);

    Placement::Pending {
        reason: if market_open {
            format!("waiting {latency}s, as a real order would")
        } else {
            // Still queued rather than rejected: this is what happens to an
            // order placed out of hours, and rejecting it would teach that
            // out-of-hours orders vanish, which is not true.
            "the exchange is closed; this will fill when it opens".to_string()
        },
        order: Box::new(order),
    }
}

/// What a fill actually cost against the price on screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Slippage {
    pub reference_price: f64,
    pub fill_price: f64,
    /// Signed against the trader: positive means the fill was worse than the
    /// price they saw. Buying higher and selling lower are both bad, and a
    /// raw price difference does not say which happened.
    pub cost_fraction: f64,
}

/// Compare a fill against the price the order was placed at.
pub fn slippage(reference_price: f64, fill_price: f64, is_buy: bool) -> Option<Slippage> {
    if reference_price <= 0.0 || !reference_price.is_finite() || !fill_price.is_finite() {
        return None;
    }

    let raw = (fill_price - reference_price) / reference_price;
    Some(Slippage {
        reference_price,
        fill_price,
        cost_fraction: if is_buy { raw } else { -raw },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(eligible: DateTime<Utc>) -> PendingOrder {
        PendingOrder {
            id: "o1".to_string(),
            symbol: "7203".to_string(),
            asset_class: "stock".to_string(),
            exchange: Some("TSE".to_string()),
            side: "buy".to_string(),
            quantity: Some(100.0),
            notional: None,
            reference_price: 3000.0,
            placed_at: Utc::now(),
            eligible_at: eligible,
        }
    }

    #[test]
    fn instant_mode_fills_even_when_the_market_is_shut() {
        // A demo that refuses to fill on a Sunday is useless to someone
        // trying the interface out on a Sunday, which is the mode's purpose.
        assert_eq!(
            place(ExecutionMode::Instant, false, 5, Utc::now(), order),
            Placement::Filled
        );
        assert_eq!(
            place(ExecutionMode::Instant, true, 5, Utc::now(), order),
            Placement::Filled
        );
    }

    #[test]
    fn realistic_mode_makes_an_order_wait() {
        let now = Utc::now();
        let placement = place(ExecutionMode::Realistic, true, 5, now, order);

        match placement {
            Placement::Pending { order, reason } => {
                assert_eq!(order.eligible_at, now + Duration::seconds(5));
                assert!(!order.is_eligible(now));
                assert!(order.is_eligible(now + Duration::seconds(5)));
                assert!(reason.contains("5s"), "{reason}");
            }
            other => panic!("expected pending, got {other:?}"),
        }
    }

    #[test]
    fn an_order_placed_out_of_hours_is_queued_rather_than_rejected() {
        // Rejecting would teach that out-of-hours orders vanish, which is
        // not what happens.
        let placement = place(ExecutionMode::Realistic, false, 5, Utc::now(), order);

        match placement {
            Placement::Pending { reason, .. } => {
                assert!(reason.contains("closed"), "{reason}");
            }
            other => panic!("expected pending, got {other:?}"),
        }
    }

    #[test]
    fn latency_is_bounded_in_both_directions() {
        // Zero would defeat the mode; forever is indistinguishable from an
        // order that was lost.
        let now = Utc::now();

        for (asked, expected) in [(0, 1), (-10, 1), (5, 5), (10_000, MAX_LATENCY_SECONDS)] {
            let placement = place(ExecutionMode::Realistic, true, asked, now, order);
            match placement {
                Placement::Pending { order, .. } => assert_eq!(
                    (order.eligible_at - now).num_seconds(),
                    expected,
                    "asked for {asked}"
                ),
                other => panic!("expected pending, got {other:?}"),
            }
        }
    }

    #[test]
    fn the_countdown_reaches_zero_and_stops() {
        let now = Utc::now();
        let pending = order(now + Duration::seconds(5));

        assert_eq!(pending.seconds_remaining(now), 5);
        assert_eq!(pending.seconds_remaining(now + Duration::seconds(5)), 0);
        // Never negative: a row counting down past zero reads as broken.
        assert_eq!(pending.seconds_remaining(now + Duration::seconds(60)), 0);
    }

    #[test]
    fn slippage_is_signed_against_the_trader_not_against_the_price() {
        // Buying higher and selling lower are both bad, and a raw price
        // difference does not say which happened.
        let bought_worse = slippage(100.0, 101.0, true).unwrap();
        assert!(bought_worse.cost_fraction > 0.0);

        let sold_worse = slippage(100.0, 99.0, false).unwrap();
        assert!(sold_worse.cost_fraction > 0.0);

        let bought_better = slippage(100.0, 99.0, true).unwrap();
        assert!(bought_better.cost_fraction < 0.0);

        let sold_better = slippage(100.0, 101.0, false).unwrap();
        assert!(sold_better.cost_fraction < 0.0);
    }

    #[test]
    fn slippage_needs_a_usable_reference_price() {
        assert!(slippage(0.0, 100.0, true).is_none());
        assert!(slippage(-5.0, 100.0, true).is_none());
        assert!(slippage(100.0, f64::NAN, true).is_none());
    }

    #[test]
    fn a_mode_round_trips_through_its_name() {
        for mode in [ExecutionMode::Instant, ExecutionMode::Realistic] {
            assert_eq!(mode.as_str().parse::<ExecutionMode>(), Ok(mode));
        }
        assert_eq!(
            "real".parse::<ExecutionMode>(),
            Ok(ExecutionMode::Realistic)
        );
        assert!("eventually".parse::<ExecutionMode>().is_err());
    }

    #[test]
    fn instant_is_the_default() {
        // A session restored without a mode must not start behaving
        // differently from how the user left it — and instant is the mode
        // that cannot surprise anyone with a pending order.
        assert_eq!(ExecutionMode::default(), ExecutionMode::Instant);
    }
}
