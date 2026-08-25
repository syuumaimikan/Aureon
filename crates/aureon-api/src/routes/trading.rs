//! The order ticket.
//!
//! Every order is priced from a freshly fetched live quote rather than from a
//! price the client supplied — a client-supplied price is a way to book a fill
//! at a price the market never printed, which would make demo results
//! meaningless.

use std::sync::Arc;

use aureon_core::{
    decimal_to_f64, AssetClass, Currency, MarketCalendar, MarketPhase, OrderType, TradeSide,
    TradingMode,
};
use aureon_paper_trading::{
    OrderRequest, OrderSource, PaperAccount, PaperTradingEngine, TradingError,
};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::OptionalAccount,
    error::ApiError,
    security::{ensure_paper_trading_enabled, require_api_key},
    services::{
        build_instrument, demo_book_for, load_paper_account, load_quote, price_in_base,
        refresh_paper_account_marks, save_paper_account,
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct PlaceOrderRequest {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    /// `buy` or `sell`.
    pub side: String,
    /// Units to trade. Use this or `notional`, not both.
    pub quantity: Option<f64>,
    /// Cash amount to trade, converted to units at the live price.
    pub notional: Option<f64>,
    /// `market` (default), `limit`, or `stop`.
    pub order_type: Option<String>,
    /// `demo` (default) or `live`. Live is refused unless enabled.
    pub mode: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PlaceOrderResponse {
    pub status: &'static str,
    pub mode: TradingMode,
    /// Live price the fill was based on, in the instrument's own currency.
    pub quote_price: f64,
    /// What that price was quoted in.
    pub quote_currency: String,
    /// What the account is denominated in.
    pub account_currency: String,
    /// The rate used. Reported rather than hidden: a fill at a price the user
    /// did not see quoted needs an explanation on the receipt, and a stale or
    /// wrong rate is otherwise invisible.
    pub fx_rate: f64,
    /// `quote_price` converted, which is what actually moved the balance.
    pub price_in_account_currency: f64,
    /// Whether the exchange was trading when this filled.
    pub market_open: bool,
    /// Set when the fill used a price the market is not currently making.
    pub stale_price_warning: Option<String>,
    pub stale_price_warning_ja: Option<String>,
    pub order: aureon_paper_trading::PaperOrder,
    pub position: Option<aureon_paper_trading::PaperPosition>,
    pub account: PaperAccount,
}

#[derive(Debug, Deserialize)]
pub struct ClosePositionRequest {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub mode: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TradingModeResponse {
    /// Mode the server is currently configured for.
    pub mode: TradingMode,
    /// Whether real-money routing is available at all on this deployment.
    pub live_trading_enabled: bool,
    pub paper_trading_enabled: bool,
    /// Modes a client may actually request right now.
    pub available_modes: Vec<TradingMode>,
    /// Why live is unavailable, when it is.
    pub live_unavailable_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AccountQuery {
    /// Re-price open positions from live quotes before returning.
    pub refresh: Option<bool>,
}

/// What the client is allowed to do, so the UI can render the mode toggle
/// honestly instead of offering a live switch that would fail.
pub async fn get_trading_mode(State(state): State<Arc<AppState>>) -> Json<TradingModeResponse> {
    let mut available_modes = vec![TradingMode::Demo];
    if state.live_trading_enabled {
        available_modes.push(TradingMode::Live);
    }

    Json(TradingModeResponse {
        mode: state.trading_mode,
        live_trading_enabled: state.live_trading_enabled,
        paper_trading_enabled: state.paper_trading_enabled,
        available_modes,
        live_unavailable_reason: if state.live_trading_enabled {
            None
        } else {
            Some(
                "Live trading requires ENABLE_LIVE_TRADING and a broker credential. \
                 Aureon is running in demo mode against real market prices."
                    .to_string(),
            )
        },
    })
}

pub async fn get_account(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    Query(query): Query<AccountQuery>,
) -> Result<Json<PaperAccount>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    let book = demo_book_for(&state, &caller);

    let account = if query.refresh.unwrap_or(true) {
        refresh_paper_account_marks(&state, &book).await?
    } else {
        load_paper_account(&state, &book).await?
    };

    Ok(Json(account))
}

pub async fn place_order(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    headers: HeaderMap,
    Json(payload): Json<PlaceOrderRequest>,
) -> Result<Json<PlaceOrderResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    require_api_key(&headers, &state)?;
    let book = demo_book_for(&state, &caller);

    let mode = resolve_mode(&state, payload.mode.as_deref())?;
    let asset_class = payload
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let side = payload
        .side
        .parse::<TradeSide>()
        .map_err(|_| ApiError::BadRequest("side must be buy or sell".to_string()))?;
    let order_type = payload
        .order_type
        .as_deref()
        .unwrap_or("market")
        .parse::<OrderType>()
        .map_err(|_| ApiError::BadRequest("order_type is invalid".to_string()))?;

    if payload.quantity.is_none() && payload.notional.is_none() {
        return Err(ApiError::BadRequest(
            "either quantity or notional is required".to_string(),
        ));
    }

    let instrument = build_instrument(&payload.symbol, asset_class, payload.exchange.as_deref())?;
    let (_, quote) = load_quote(&state, instrument.clone()).await?;
    let quote_price = decimal_to_f64(&quote.last_price);
    if quote_price <= 0.0 {
        return Err(ApiError::ServiceUnavailable(format!(
            "no live price available for {}",
            instrument.symbol
        )));
    }

    let instrument_for_status = instrument.clone();
    let mut account = load_paper_account(&state, &book).await?;

    // The engine is single-currency by construction: everything it touches is
    // already in the account's currency. This is the boundary that makes that
    // true. Without it a JPY account buying a USD-quoted share would spend
    // the dollar figure in yen -- an error that surfaces as profit rather
    // than as a failure, because every number involved stays plausible.
    let base: Currency = account
        .base_currency
        .parse()
        .map_err(ApiError::InternalMessage)?;
    let (mark_price, fx, quoted_currency) =
        price_in_base(&state, &instrument, quote_price, base).await?;

    let receipt = PaperTradingEngine::place_order(
        &mut account,
        OrderRequest {
            instrument,
            side,
            order_type,
            quantity: payload.quantity,
            notional: payload.notional,
            mark_price,
            source: OrderSource::Manual,
        },
        mode,
    )
    .map_err(map_trading_error)?;

    save_paper_account(&state, &book, &account).await?;

    let (market_open, warning_en, warning_ja) = closed_market_warning(&instrument_for_status);

    Ok(Json(PlaceOrderResponse {
        status: "filled",
        mode,
        quote_price,
        quote_currency: quoted_currency.code().to_string(),
        account_currency: base.code().to_string(),
        fx_rate: fx,
        price_in_account_currency: mark_price,
        market_open,
        stale_price_warning: warning_en,
        stale_price_warning_ja: warning_ja,
        order: receipt.order,
        position: receipt.position,
        account,
    }))
}

pub async fn close_position(
    State(state): State<Arc<AppState>>,
    caller: OptionalAccount,
    headers: HeaderMap,
    Json(payload): Json<ClosePositionRequest>,
) -> Result<Json<PlaceOrderResponse>, ApiError> {
    ensure_paper_trading_enabled(&state)?;
    require_api_key(&headers, &state)?;
    let book = demo_book_for(&state, &caller);

    let mode = resolve_mode(&state, payload.mode.as_deref())?;
    let asset_class = payload
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let instrument = build_instrument(&payload.symbol, asset_class, payload.exchange.as_deref())?;

    let (_, quote) = load_quote(&state, instrument.clone()).await?;
    let quote_price = decimal_to_f64(&quote.last_price);
    if quote_price <= 0.0 {
        return Err(ApiError::ServiceUnavailable(format!(
            "no live price available for {}",
            instrument.symbol
        )));
    }

    let instrument_for_status = instrument.clone();
    let mut account = load_paper_account(&state, &book).await?;

    // Converted for the same reason the opening fill is: the position was
    // booked in the account's currency, so closing it against the raw quote
    // would realise a P&L computed from two different currencies.
    let base: Currency = account
        .base_currency
        .parse()
        .map_err(ApiError::InternalMessage)?;
    let (close_price, fx, quoted_currency) =
        price_in_base(&state, &instrument, quote_price, base).await?;

    let receipt = PaperTradingEngine::close_position(
        &mut account,
        &instrument,
        close_price,
        OrderSource::Manual,
        mode,
    )
    .map_err(map_trading_error)?;

    save_paper_account(&state, &book, &account).await?;

    let (market_open, warning_en, warning_ja) = closed_market_warning(&instrument_for_status);

    Ok(Json(PlaceOrderResponse {
        status: "closed",
        mode,
        quote_price,
        quote_currency: quoted_currency.code().to_string(),
        account_currency: base.code().to_string(),
        fx_rate: fx,
        price_in_account_currency: close_price,
        market_open,
        stale_price_warning: warning_en,
        stale_price_warning_ja: warning_ja,
        order: receipt.order,
        position: receipt.position,
        account,
    }))
}

/// Resolve the requested mode, refusing live unless the deployment allows it.
fn resolve_mode(state: &AppState, requested: Option<&str>) -> Result<TradingMode, ApiError> {
    let mode = match requested {
        Some(value) => value
            .parse::<TradingMode>()
            .map_err(|_| ApiError::BadRequest("mode must be demo or live".to_string()))?,
        None => state.trading_mode,
    };

    if mode.is_real_money() && !state.live_trading_enabled {
        return Err(ApiError::Forbidden(
            "live trading is not enabled on this deployment".to_string(),
        ));
    }

    Ok(mode)
}

/// Warn when a demo fill used a price the market is not currently making.
///
/// Silently filling at a stale weekend price would make demo results look
/// achievable when they are not, so the response says so explicitly.
fn closed_market_warning(
    instrument: &aureon_core::InstrumentId,
) -> (bool, Option<String>, Option<String>) {
    let calendar =
        MarketCalendar::for_instrument(instrument.asset_class, instrument.exchange.as_deref());
    let status = calendar.status();

    if status.is_open {
        return (true, None, None);
    }

    let phase = match status.phase {
        MarketPhase::Break => "on a midday break",
        MarketPhase::Holiday => "closed for a holiday",
        MarketPhase::Weekend => "closed for the weekend",
        _ => "closed",
    };
    let phase_ja = match status.phase {
        MarketPhase::Break => "昼休み中",
        MarketPhase::Holiday => "休場日",
        MarketPhase::Weekend => "週末休場中",
        _ => "時間外",
    };

    (
        false,
        Some(format!(
            "{} is {phase}. This fill used the last traded price, which may be stale.",
            calendar.display_name()
        )),
        Some(format!(
            "{}は{phase_ja}です。この約定は直近の取引価格を使用しており、現在の実勢と異なる可能性があります。",
            calendar.display_name()
        )),
    )
}

fn map_trading_error(error: TradingError) -> ApiError {
    match error {
        TradingError::LiveTradingDisabled => ApiError::Forbidden(error.to_string()),
        TradingError::NoPosition(_) => ApiError::BadRequest(error.to_string()),
        other => ApiError::BadRequest(other.to_string()),
    }
}
