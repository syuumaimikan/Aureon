//! Risk figures for an instrument: VaR, CVaR, drawdown, and a simulation.
//!
//! # Two answers, kept apart
//!
//! The Monte Carlo run and the AI forecast answer different questions, and
//! this endpoint returns them side by side rather than blended. The
//! simulation asks what happens if returns keep behaving as they have; the
//! model has a view about whether they will. Averaging the two would produce
//! a number that is neither, and hide the disagreement that is worth seeing.

use std::sync::Arc;

use aureon_core::{decimal_to_f64, AssetClass, Timeframe};
use aureon_risk::{monte_carlo, var};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{build_instrument, historical_request, load_candles},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct RiskQuery {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    #[serde(default = "default_timeframe")]
    pub timeframe: String,
    /// How much history to measure from.
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// How far the simulation runs, in bars.
    #[serde(default = "default_horizon")]
    pub horizon: usize,
    #[serde(default = "default_paths")]
    pub paths: usize,
}

fn default_timeframe() -> String {
    "d1".to_string()
}
fn default_limit() -> usize {
    500
}
fn default_horizon() -> usize {
    30
}
fn default_paths() -> usize {
    monte_carlo::DEFAULT_PATHS
}

#[derive(Debug, Serialize)]
pub struct RiskResponse {
    pub symbol: String,
    pub timeframe: String,
    /// How many returns the figures rest on.
    pub observations: usize,
    /// Bars per year for this timeframe, so a reader can see what the
    /// annualised volatility was annualised by.
    pub periods_per_year: f64,
    pub profile: var::RiskProfile,
    /// `None` when there is not enough history to estimate parameters from.
    /// Absent rather than flat: a fan drawn from nothing looks as confident
    /// as one drawn from years.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simulation: Option<monte_carlo::Simulation>,
}

/// Bars per year, so volatility is annualised by the right figure.
///
/// Getting this wrong scales the answer by the square root of the ratio,
/// which is large and entirely silent — an hourly series annualised as daily
/// reports about a sixth of the real volatility.
fn periods_per_year(timeframe: Timeframe, asset_class: AssetClass) -> f64 {
    // Crypto trades every day; equities do not.
    let trading_days = if matches!(asset_class, AssetClass::Crypto) {
        365.0
    } else {
        252.0
    };
    let hours_per_day = if matches!(asset_class, AssetClass::Crypto) {
        24.0
    } else {
        6.5
    };

    match timeframe {
        Timeframe::M1 => trading_days * hours_per_day * 60.0,
        Timeframe::M5 => trading_days * hours_per_day * 12.0,
        Timeframe::M15 => trading_days * hours_per_day * 4.0,
        Timeframe::H1 => trading_days * hours_per_day,
        Timeframe::H4 => trading_days * hours_per_day / 4.0,
        Timeframe::D1 => trading_days,
        Timeframe::W1 => 52.0,
    }
}

pub async fn get_risk(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RiskQuery>,
) -> Result<Json<RiskResponse>, ApiError> {
    let asset_class = query
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let timeframe = query
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;

    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;
    let request = historical_request(instrument.clone(), timeframe, query.limit.clamp(60, 2_000))?;
    let (_, candles) = load_candles(&state, request).await?;

    if candles.len() < 2 {
        return Err(ApiError::ServiceUnavailable(
            "not enough price history to measure risk from".to_string(),
        ));
    }

    // Simple returns between consecutive closes. Log returns would be
    // marginally better behaved, but every figure downstream is quoted as a
    // percentage move and mixing the two conventions is how a 2% loss turns
    // into a 2.02% one for no reason anybody can find later.
    let closes: Vec<f64> = candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.close))
        .filter(|price| *price > 0.0)
        .collect();

    let returns: Vec<f64> = closes
        .windows(2)
        .map(|pair| (pair[1] - pair[0]) / pair[0])
        .filter(|value| value.is_finite())
        .collect();

    let annualiser = periods_per_year(timeframe, asset_class);
    let profile = var::profile(&returns, annualiser);

    // Seeded from the instrument and the day, so asking twice gives the same
    // answer while the figures still move as new bars arrive.
    let seed = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        instrument.symbol.hash(&mut hasher);
        timeframe.to_string().hash(&mut hasher);
        closes.len().hash(&mut hasher);
        hasher.finish()
    };

    let simulation = monte_carlo::estimate_parameters(&returns).and_then(|(drift, sigma)| {
        monte_carlo::simulate(
            *closes.last()?,
            drift,
            sigma,
            query.horizon.clamp(1, 365),
            query.paths,
            seed,
        )
    });

    // The third method, computed by the simulation itself from every path.
    // Each estimate carries its own horizon, so a client can see that these
    // look thirty bars ahead while the other two look one.
    let mut profile = profile;
    if let Some(simulation) = simulation.as_ref() {
        profile
            .estimates
            .extend(simulation.var_estimates.iter().cloned());
    }

    Ok(Json(RiskResponse {
        symbol: instrument.symbol,
        timeframe: timeframe.to_string(),
        observations: returns.len(),
        periods_per_year: annualiser,
        profile,
        simulation,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crypto_is_annualised_over_every_day_of_the_year() {
        // Equities trade about 252 days; crypto never closes. Using one for
        // the other misstates volatility by about 20%.
        assert_eq!(periods_per_year(Timeframe::D1, AssetClass::Crypto), 365.0);
        assert_eq!(periods_per_year(Timeframe::D1, AssetClass::Stock), 252.0);
    }

    #[test]
    fn an_hourly_series_is_annualised_by_far_more_than_a_daily_one() {
        // The failure this guards against is silent: an hourly series
        // annualised as daily reports about a sixth of the real volatility.
        let hourly = periods_per_year(Timeframe::H1, AssetClass::Stock);
        let daily = periods_per_year(Timeframe::D1, AssetClass::Stock);

        assert!(hourly > daily * 6.0, "{hourly} vs {daily}");
        assert_eq!(hourly, 252.0 * 6.5);
    }

    #[test]
    fn every_timeframe_has_a_positive_annualiser() {
        // A zero would make volatility zero and a risk panel read as safe.
        for timeframe in [
            Timeframe::M1,
            Timeframe::M5,
            Timeframe::M15,
            Timeframe::H1,
            Timeframe::H4,
            Timeframe::D1,
            Timeframe::W1,
        ] {
            for class in [AssetClass::Stock, AssetClass::Crypto] {
                assert!(
                    periods_per_year(timeframe, class) > 0.0,
                    "{timeframe:?} {class:?}"
                );
            }
        }
    }

    #[test]
    fn longer_bars_annualise_by_less_than_shorter_ones() {
        let mut previous = f64::MAX;
        for timeframe in [
            Timeframe::M1,
            Timeframe::M5,
            Timeframe::M15,
            Timeframe::H1,
            Timeframe::H4,
            Timeframe::D1,
            Timeframe::W1,
        ] {
            let current = periods_per_year(timeframe, AssetClass::Stock);
            assert!(current < previous, "{timeframe:?} broke the ordering");
            previous = current;
        }
    }
}
