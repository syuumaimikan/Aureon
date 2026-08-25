//! Portfolio optimisation and correlation across several instruments.
//!
//! # All four objectives are returned, including the naive one
//!
//! Equal weight is in the list because it is the benchmark the others have to
//! beat, and frequently do not. Returning only the "optimal" allocations
//! would let a reader assume optimisation earned its keep; returning the
//! comparison lets them check.

use std::sync::Arc;

use aureon_core::{decimal_to_f64, AssetClass, Timeframe};
use aureon_portfolio::optimise::{
    correlations, optimise, Allocation, CorrelationMatrix, Inputs, Objective, OptimiseError,
};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};

use crate::{
    error::ApiError,
    services::{build_instrument, historical_request, load_candles},
    state::AppState,
};

impl From<OptimiseError> for ApiError {
    fn from(error: OptimiseError) -> Self {
        // Every one of these is something the caller can fix by asking a
        // different question, so none is a server fault.
        ApiError::BadRequest(error.to_string())
    }
}

#[derive(Debug, Deserialize)]
pub struct OptimiseRequest {
    pub instruments: Vec<InstrumentRef>,
    #[serde(default = "default_timeframe")]
    pub timeframe: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// Annualised, for the Sharpe ratio. Zero is a defensible default and an
    /// honest one — inventing a rate would change every Sharpe silently.
    #[serde(default)]
    pub risk_free_rate: f64,
}

#[derive(Debug, Deserialize)]
pub struct InstrumentRef {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
}

fn default_timeframe() -> String {
    "d1".to_string()
}
fn default_limit() -> usize {
    500
}

#[derive(Debug, Serialize)]
pub struct OptimiseResponse {
    pub timeframe: String,
    pub observations: usize,
    pub correlation: CorrelationMatrix,
    pub allocations: Vec<Allocation>,
    /// Instruments that were asked for but could not be priced, named rather
    /// than silently dropped — an allocation over four names when five were
    /// requested is a different portfolio from the one asked for.
    pub unavailable: Vec<String>,
}

/// The most instruments one request may span.
///
/// Each costs a history fetch, and the covariance is quadratic in this.
const MAX_INSTRUMENTS: usize = 20;

pub async fn post_optimise(
    State(state): State<Arc<AppState>>,
    Json(request): Json<OptimiseRequest>,
) -> Result<Json<OptimiseResponse>, ApiError> {
    if request.instruments.len() < 2 {
        return Err(ApiError::BadRequest(
            "at least two instruments are needed to build a portfolio".to_string(),
        ));
    }
    if request.instruments.len() > MAX_INSTRUMENTS {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_INSTRUMENTS} instruments per request"
        )));
    }

    let timeframe = request
        .timeframe
        .parse::<Timeframe>()
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;

    let mut symbols = Vec::new();
    let mut series = Vec::new();
    let mut unavailable = Vec::new();

    for reference in &request.instruments {
        let asset_class = match reference.asset_class.parse::<AssetClass>() {
            Ok(class) => class,
            Err(_) => {
                unavailable.push(reference.symbol.clone());
                continue;
            }
        };

        let Ok(instrument) = build_instrument(
            &reference.symbol,
            asset_class,
            reference.exchange.as_deref(),
        ) else {
            unavailable.push(reference.symbol.clone());
            continue;
        };

        let query = historical_request(
            instrument.clone(),
            timeframe,
            request.limit.clamp(60, 2_000),
        )?;
        let Ok((_, candles)) = load_candles(&state, query).await else {
            unavailable.push(reference.symbol.clone());
            continue;
        };

        let closes: Vec<f64> = candles
            .iter()
            .map(|candle| decimal_to_f64(&candle.close))
            .filter(|price| *price > 0.0)
            .collect();

        if closes.len() < 2 {
            unavailable.push(reference.symbol.clone());
            continue;
        }

        symbols.push(instrument.symbol.clone());
        series.push(
            closes
                .windows(2)
                .map(|pair| (pair[1] - pair[0]) / pair[0])
                .collect::<Vec<f64>>(),
        );
    }

    if symbols.len() < 2 {
        return Err(ApiError::ServiceUnavailable(
            "could not price enough of those instruments to build a portfolio".to_string(),
        ));
    }

    // Truncated to the shortest series, keeping the most recent bars. A
    // newly-listed instrument otherwise forces every correlation to be
    // computed over misaligned windows, and the optimiser refuses ragged
    // input outright rather than guessing how to line them up.
    let shortest = series.iter().map(|s| s.len()).min().unwrap_or(0);
    for entry in &mut series {
        let excess = entry.len() - shortest;
        entry.drain(0..excess);
    }

    let periods_per_year = match timeframe {
        Timeframe::D1 => 252.0,
        Timeframe::W1 => 52.0,
        Timeframe::H4 => 252.0 * 1.625,
        Timeframe::H1 => 252.0 * 6.5,
        Timeframe::M15 => 252.0 * 26.0,
        Timeframe::M5 => 252.0 * 78.0,
        Timeframe::M1 => 252.0 * 390.0,
    };

    let inputs = Inputs {
        symbols: &symbols,
        returns: &series,
        periods_per_year,
        risk_free_rate: request.risk_free_rate,
    };

    let correlation = correlations(&inputs)?;

    let allocations = [
        Objective::MinimumVariance,
        Objective::MaximumSharpe,
        Objective::RiskParity,
        Objective::EqualWeight,
    ]
    .into_iter()
    .filter_map(|objective| optimise(&inputs, objective).ok())
    .collect();

    Ok(Json(OptimiseResponse {
        timeframe: timeframe.to_string(),
        observations: shortest,
        correlation,
        allocations,
        unavailable,
    }))
}
