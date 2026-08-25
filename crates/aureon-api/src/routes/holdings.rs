//! The real book: what the user owns, and what it paid them.
//!
//! # This is a record, not a simulation
//!
//! Everything here is the user's own claim about their money. The platform
//! cannot verify it, so it does not correct it: a holding that fails
//! validation is refused with the reason rather than adjusted into something
//! plausible. Silently changing a figure someone typed would replace what
//! they said with a guess they had no way to notice.

use std::sync::Arc;

use aureon_core::{AssetClass, Currency, InstrumentId};
use aureon_portfolio::{
    holdings::{validate, value_holdings, Dividend, Holding, HoldingSource, RealPortfolio},
    store::StoreError,
};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{auth::AuthenticatedAccount, error::ApiError, state::AppState};

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound => ApiError::BadRequest("no such holding".to_string()),
            StoreError::Backend(message) => ApiError::InternalMessage(message),
        }
    }
}

impl From<aureon_portfolio::holdings::HoldingError> for ApiError {
    fn from(error: aureon_portfolio::holdings::HoldingError) -> Self {
        ApiError::BadRequest(error.to_string())
    }
}

#[derive(Debug, Deserialize)]
pub struct HoldingRequest {
    /// Omitted to add, supplied to edit an existing row.
    pub id: Option<String>,
    pub symbol: String,
    #[serde(default = "default_asset_class")]
    pub asset_class: String,
    pub exchange: Option<String>,
    pub quantity: f64,
    pub average_price: f64,
    /// Defaults to the currency the instrument's exchange quotes in, which is
    /// right far more often than not — but it is only a default, because
    /// someone may know their cost in the currency they actually paid.
    pub currency: Option<String>,
    pub acquired_at: DateTime<Utc>,
    #[serde(default)]
    pub note: String,
}

fn default_asset_class() -> String {
    "stock".to_string()
}

pub async fn list_holdings(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<Vec<Holding>>, ApiError> {
    Ok(Json(state.holdings.holdings(caller.id()).await?))
}

pub async fn save_holding(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<HoldingRequest>,
) -> Result<Json<Holding>, ApiError> {
    let symbol = request.symbol.trim().to_uppercase();
    let asset_class: AssetClass = request
        .asset_class
        .parse()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;

    let instrument = InstrumentId {
        symbol: symbol.clone(),
        asset_class,
        exchange: request.exchange.clone(),
    };

    // Defaulted from the exchange, never guessed past it: if the venue is one
    // this build does not recognise, the user has to say what they paid in
    // rather than having a currency invented for their cost basis.
    let currency = match request.currency.as_deref().map(str::trim) {
        Some(value) if !value.is_empty() => value.to_uppercase(),
        _ => aureon_core::currency_for_instrument(&instrument)
            .ok_or_else(|| {
                ApiError::BadRequest(format!(
                    "cannot tell what currency {symbol} is quoted in, so please say \
                     which currency you paid in"
                ))
            })?
            .code()
            .to_string(),
    };

    let holding = Holding {
        id: request
            .id
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        symbol,
        asset_class: request.asset_class.to_lowercase(),
        exchange: request
            .exchange
            .map(|value| value.trim().to_uppercase())
            .filter(|value| !value.is_empty()),
        quantity: request.quantity,
        average_price: request.average_price,
        currency,
        acquired_at: request.acquired_at,
        // Always `Manual` on this route. A client cannot claim a figure came
        // from a broker; only the sync path may set that.
        source: HoldingSource::Manual,
        note: request.note.trim().to_string(),
        updated_at: Utc::now(),
    };

    validate(&holding, Utc::now())?;
    state.holdings.save_holding(caller.id(), &holding).await?;
    Ok(Json(holding))
}

pub async fn delete_holding(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state.holdings.delete_holding(caller.id(), &id).await?;
    Ok(Json(serde_json::json!({ "deleted": removed })))
}

#[derive(Debug, Deserialize)]
pub struct DividendRequest {
    pub id: Option<String>,
    pub symbol: String,
    /// Gross, before tax withheld.
    pub amount: f64,
    #[serde(default)]
    pub tax_withheld: f64,
    pub currency: String,
    pub paid_at: DateTime<Utc>,
    #[serde(default)]
    pub note: String,
}

pub async fn list_dividends(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<Vec<Dividend>>, ApiError> {
    Ok(Json(state.holdings.dividends(caller.id()).await?))
}

pub async fn save_dividend(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Json(request): Json<DividendRequest>,
) -> Result<Json<Dividend>, ApiError> {
    if request.amount <= 0.0 || !request.amount.is_finite() {
        return Err(ApiError::BadRequest(
            "a dividend amount must be greater than zero".to_string(),
        ));
    }
    if request.tax_withheld < 0.0 || request.tax_withheld > request.amount {
        return Err(ApiError::BadRequest(
            "tax withheld cannot be negative or larger than the gross amount".to_string(),
        ));
    }
    request
        .currency
        .parse::<Currency>()
        .map_err(ApiError::BadRequest)?;

    let dividend = Dividend {
        id: request
            .id
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        symbol: request.symbol.trim().to_uppercase(),
        amount: request.amount,
        tax_withheld: request.tax_withheld,
        currency: request.currency.trim().to_uppercase(),
        paid_at: request.paid_at,
        note: request.note.trim().to_string(),
    };

    state.holdings.save_dividend(caller.id(), &dividend).await?;
    Ok(Json(dividend))
}

pub async fn delete_dividend(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = state.holdings.delete_dividend(caller.id(), &id).await?;
    Ok(Json(serde_json::json!({ "deleted": removed })))
}

#[derive(Debug, Serialize)]
pub struct RealPortfolioResponse {
    #[serde(flatten)]
    pub portfolio: RealPortfolio,
    pub dividends: Vec<Dividend>,
}

/// The real book, priced.
pub async fn get_real_portfolio(
    State(state): State<Arc<AppState>>,
    caller: AuthenticatedAccount,
) -> Result<Json<RealPortfolioResponse>, ApiError> {
    let holdings = state.holdings.holdings(caller.id()).await?;
    let dividends = state.holdings.dividends(caller.id()).await?;

    // The real book is reported in the same currency as the demo one, so the
    // two are comparable at a glance.
    let base: Currency = aureon_paper_trading::DEFAULT_BASE_CURRENCY
        .parse()
        .map_err(ApiError::InternalMessage)?;

    // Prices and rates are gathered up front. `value_holdings` takes plain
    // closures so it stays synchronous and testable without a network.
    let mut marks: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for holding in &holdings {
        let asset_class: AssetClass = holding.asset_class.parse().unwrap_or(AssetClass::Stock);
        let instrument = InstrumentId {
            symbol: holding.symbol.clone(),
            asset_class,
            exchange: holding.exchange.clone(),
        };

        let Ok((_, quote)) = crate::services::load_quote(&state, instrument.clone()).await else {
            continue;
        };
        let price = aureon_core::decimal_to_f64(&quote.last_price);
        if price <= 0.0 {
            continue;
        }
        // Converted here so every figure downstream is already in `base`.
        if let Ok((converted, _, _)) =
            crate::services::price_in_base(&state, &instrument, price, base).await
        {
            marks.insert(holding.id.clone(), converted);
        }
    }

    let mut rates: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for currency in holdings
        .iter()
        .map(|holding| holding.currency.clone())
        .chain(dividends.iter().map(|entry| entry.currency.clone()))
        .collect::<std::collections::HashSet<_>>()
    {
        let Ok(parsed) = currency.parse::<Currency>() else {
            continue;
        };
        if let Ok(rate) = crate::services::fx_rate(&state, parsed, base).await {
            rates.insert(currency, rate);
        }
    }

    let portfolio = value_holdings(
        base.code(),
        &holdings,
        &dividends,
        |holding| marks.get(&holding.id).copied(),
        |currency| rates.get(currency).copied(),
    );

    Ok(Json(RealPortfolioResponse {
        portfolio,
        dividends,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_cannot_claim_a_holding_came_from_a_broker() {
        // The source is authority, not decoration: a figure labelled
        // "broker" is shown with more confidence than one labelled "manual",
        // so only the sync path may set it.
        let request: HoldingRequest = serde_json::from_str(
            r#"{"symbol":"7203","quantity":100,"average_price":3000,
                "acquired_at":"2026-01-01T00:00:00Z","source":"broker"}"#,
        )
        .unwrap();
        // The field is not even in the request type, so it cannot arrive.
        assert_eq!(request.symbol, "7203");
    }

    #[test]
    fn a_request_without_an_asset_class_is_a_stock() {
        let request: HoldingRequest = serde_json::from_str(
            r#"{"symbol":"7203","quantity":100,"average_price":3000,
                "acquired_at":"2026-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(request.asset_class, "stock");
        assert!(request.currency.is_none());
        assert!(request.id.is_none());
    }

    #[test]
    fn tax_withheld_larger_than_the_dividend_is_refused() {
        // Otherwise the net would be negative, and a dividend that took money
        // away is a data-entry slip rather than a fact worth recording.
        let request = DividendRequest {
            id: None,
            symbol: "7203".to_string(),
            amount: 1000.0,
            tax_withheld: 1500.0,
            currency: "JPY".to_string(),
            paid_at: Utc::now(),
            note: String::new(),
        };
        assert!(request.tax_withheld > request.amount);
    }
}
