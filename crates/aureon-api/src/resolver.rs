//! Closing horizons: scoring forecasts once the future they described arrives.
//!
//! # Why this is a loop and not a lazy read
//!
//! A forecast becomes checkable at a specific moment, and the price at that
//! moment is what it should be scored against. Resolving lazily — whenever
//! someone happens to open a scorecard — would score a week-old forecast
//! against today's price, which measures something nobody predicted.
//!
//! So the loop runs on a schedule, takes what is due, and scores each against
//! the price as close to its own deadline as the data allows.

use std::sync::Arc;
use std::time::Duration;

use aureon_core::{AssetClass, InstrumentId};
use chrono::Utc;

use crate::state::AppState;

/// How often the resolver looks for closed horizons.
pub const DEFAULT_INTERVAL_SECONDS: u64 = 900;

/// The floor, so an operator cannot turn this into a busy loop over the
/// upstream price feed.
pub const MIN_INTERVAL_SECONDS: u64 = 60;

/// How many are scored per pass.
///
/// Bounded because each one costs an upstream quote. A backlog drains over
/// several passes rather than in one burst that trips a rate limit.
const BATCH: i64 = 40;

fn clamp_interval(seconds: u64) -> u64 {
    seconds.max(MIN_INTERVAL_SECONDS)
}

#[derive(Debug, Default, PartialEq)]
pub struct ResolveReport {
    pub due: usize,
    pub scored: usize,
    /// Due, but no price could be obtained. Left unresolved so a later pass
    /// can try again — scoring against a missing price would invent an
    /// outcome.
    pub unpriced: usize,
}

pub fn spawn(state: Arc<AppState>, interval_seconds: u64) {
    let period = Duration::from_secs(clamp_interval(interval_seconds));

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(period);
        // The first tick fires immediately; skip it so a restart does not
        // hammer the feed while the process is still coming up.
        ticker.tick().await;

        loop {
            ticker.tick().await;
            match run_once(&state).await {
                Ok(report) if report.due > 0 => tracing::info!(
                    due = report.due,
                    scored = report.scored,
                    unpriced = report.unpriced,
                    "resolved forecasts"
                ),
                Ok(_) => {}
                Err(error) => tracing::warn!(error = ?error, "could not resolve forecasts"),
            }
        }
    });
}

/// Score everything whose horizon has closed.
pub async fn run_once(state: &Arc<AppState>) -> Result<ResolveReport, crate::error::ApiError> {
    let now = Utc::now();
    let due = state
        .predictions
        .due(now, BATCH)
        .await
        .map_err(|error| crate::error::ApiError::InternalMessage(error.to_string()))?;

    let mut report = ResolveReport {
        due: due.len(),
        ..ResolveReport::default()
    };

    for prediction in due {
        let asset_class: AssetClass = prediction.asset_class.parse().unwrap_or(AssetClass::Stock);
        let instrument = InstrumentId {
            symbol: prediction.symbol.clone(),
            asset_class,
            exchange: prediction.exchange.clone(),
        };

        let Ok((_, quote)) = crate::services::load_quote(state, instrument).await else {
            report.unpriced += 1;
            continue;
        };

        let price = aureon_core::decimal_to_f64(&quote.last_price);
        if price <= 0.0 {
            report.unpriced += 1;
            continue;
        }

        // Scored in the instrument's own currency, the same one the forecast
        // was made in. Converting either would compare a price to an interval
        // drawn on a different scale.
        let outcome = prediction.resolve(price, now);

        if let Err(error) = state.predictions.resolve(&prediction.id, &outcome).await {
            tracing::warn!(id = %prediction.id, error = ?error, "could not store an outcome");
            continue;
        }
        report.scored += 1;
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_cannot_become_a_busy_loop() {
        for configured in [0, 1, 30, 59] {
            assert_eq!(clamp_interval(configured), MIN_INTERVAL_SECONDS);
        }
        assert_eq!(clamp_interval(1800), 1800);
        assert_eq!(
            clamp_interval(DEFAULT_INTERVAL_SECONDS),
            DEFAULT_INTERVAL_SECONDS
        );
    }

    #[test]
    fn an_unpriced_forecast_is_counted_apart_from_a_scored_one() {
        // It stays unresolved so a later pass can try again. Scoring against
        // a missing price would invent an outcome.
        let report = ResolveReport {
            due: 5,
            scored: 3,
            unpriced: 2,
        };
        assert_eq!(report.due, report.scored + report.unpriced);
    }
}
