//! Exchange hours and holidays.
//!
//! The workspace needs three different views of the same calendar: whether one
//! instrument is trading right now, whether *any* market is open (for the
//! header), and the holiday schedule for a year. All three are cheap pure
//! computations, so none of them touch the network.

use std::sync::Arc;

use aureon_core::{
    AssetClass, MarketCalendar, MarketStatus, SessionWindow, EarlyClose, Holiday,
};
use aureon_market::find_symbol;
use axum::{
    extract::{Query, State},
    Json,
};
use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{error::ApiError, services::build_instrument, state::AppState};

#[derive(Debug, Deserialize)]
pub struct MarketStatusQuery {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    /// Evaluate at a specific instant instead of now. RFC 3339.
    pub at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MarketStatusResponse {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub display_name: String,
    pub display_name_ja: String,
    pub calendar_key: &'static str,
    pub calendar_name: &'static str,
    pub status: MarketStatus,
}

/// Trading status for one instrument.
pub async fn get_market_status(
    State(_state): State<Arc<AppState>>,
    Query(query): Query<MarketStatusQuery>,
) -> Result<Json<MarketStatusResponse>, ApiError> {
    let asset_class = query
        .asset_class
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;
    let instrument = build_instrument(&query.symbol, asset_class, query.exchange.as_deref())?;

    let at = match query.at.as_deref() {
        Some(value) => chrono::DateTime::parse_from_rfc3339(value)
            .map_err(|_| ApiError::BadRequest("at must be an RFC 3339 timestamp".to_string()))?
            .with_timezone(&Utc),
        None => Utc::now(),
    };

    let calendar = MarketCalendar::for_instrument(asset_class, instrument.exchange.as_deref());
    let (display_name, display_name_ja) =
        match find_symbol(&instrument.symbol, instrument.exchange.as_deref()) {
            Some(entry) => (entry.display_name.clone(), entry.display_name_ja.clone()),
            None => (instrument.symbol.clone(), instrument.symbol.clone()),
        };

    Ok(Json(MarketStatusResponse {
        symbol: instrument.symbol.clone(),
        asset_class: instrument.asset_class.to_string(),
        exchange: instrument.exchange.clone(),
        display_name,
        display_name_ja,
        calendar_key: calendar.as_str(),
        calendar_name: calendar.display_name(),
        status: calendar.status_at(at),
    }))
}

#[derive(Debug, Serialize)]
pub struct VenueStatus {
    pub calendar_key: &'static str,
    pub calendar_name: &'static str,
    pub status: MarketStatus,
}

#[derive(Debug, Serialize)]
pub struct MarketBoardResponse {
    pub as_of: chrono::DateTime<Utc>,
    /// True when at least one venue is trading.
    pub any_open: bool,
    pub venues: Vec<VenueStatus>,
}

/// Status for every venue Aureon covers, for the workspace header.
pub async fn get_market_board() -> Json<MarketBoardResponse> {
    let at = Utc::now();
    let venues: Vec<VenueStatus> = [
        MarketCalendar::UnitedStates,
        MarketCalendar::Tokyo,
        MarketCalendar::Continuous,
        MarketCalendar::Forex,
        MarketCalendar::Futures,
    ]
    .into_iter()
    .map(|calendar| VenueStatus {
        calendar_key: calendar.as_str(),
        calendar_name: calendar.display_name(),
        status: calendar.status_at(at),
    })
    .collect();

    Json(MarketBoardResponse {
        as_of: at,
        any_open: venues.iter().any(|venue| venue.status.is_open),
        venues,
    })
}

#[derive(Debug, Deserialize)]
pub struct HolidayQuery {
    /// `united_states`, `tokyo`, `forex`, `futures`, or `continuous`.
    pub calendar: Option<String>,
    /// Resolve the calendar from an instrument instead.
    pub symbol: Option<String>,
    pub asset_class: Option<String>,
    pub exchange: Option<String>,
    pub year: Option<i32>,
}

#[derive(Debug, Serialize)]
pub struct HolidayEntry {
    pub date: NaiveDate,
    pub name_en: String,
    pub name_ja: String,
    /// Whether the exchange would otherwise have traded that weekday.
    pub falls_on_weekday: bool,
}

#[derive(Debug, Serialize)]
pub struct EarlyCloseEntry {
    pub date: NaiveDate,
    pub reason_en: String,
    pub reason_ja: String,
    pub sessions: Vec<SessionWindow>,
}

#[derive(Debug, Serialize)]
pub struct HolidayResponse {
    pub calendar_key: &'static str,
    pub calendar_name: &'static str,
    pub timezone: String,
    pub year: i32,
    pub holiday_count: usize,
    pub holidays: Vec<HolidayEntry>,
    pub early_closes: Vec<EarlyCloseEntry>,
    /// Regular hours, as an example day, so the UI can show "09:00–15:30".
    pub example_sessions: Vec<SessionWindow>,
}

/// The holiday schedule and regular hours for a calendar year.
pub async fn get_holidays(
    Query(query): Query<HolidayQuery>,
) -> Result<Json<HolidayResponse>, ApiError> {
    let calendar = resolve_calendar(&query)?;
    let year = query.year.unwrap_or_else(|| Utc::now().year());
    if !(1980..=2099).contains(&year) {
        return Err(ApiError::BadRequest(
            "year must be between 1980 and 2099".to_string(),
        ));
    }

    let holidays: Vec<HolidayEntry> = holidays_for(calendar, year)
        .into_iter()
        .map(|holiday: Holiday| HolidayEntry {
            date: holiday.date,
            name_en: holiday.name_en.to_string(),
            name_ja: holiday.name_ja.to_string(),
            falls_on_weekday: !matches!(
                holiday.date.weekday(),
                chrono::Weekday::Sat | chrono::Weekday::Sun
            ),
        })
        .collect();

    let early_closes: Vec<EarlyCloseEntry> = match calendar {
        MarketCalendar::UnitedStates => aureon_core::united_states_early_closes(year)
            .into_iter()
            .map(|close: EarlyClose| EarlyCloseEntry {
                date: close.date,
                reason_en: close.reason_en.to_string(),
                reason_ja: close.reason_ja.to_string(),
                sessions: calendar.sessions_on(close.date),
            })
            // Only report days the exchange actually opens.
            .filter(|entry| !entry.sessions.is_empty())
            .collect(),
        _ => Vec::new(),
    };

    // Find a normal trading day to advertise the regular hours with, skipping
    // weekends, holidays, and any early close.
    let example_sessions = first_regular_day(calendar, year)
        .map(|day| calendar.sessions_on(day))
        .unwrap_or_default();

    Ok(Json(HolidayResponse {
        calendar_key: calendar.as_str(),
        calendar_name: calendar.display_name(),
        timezone: calendar.timezone().name().to_string(),
        year,
        holiday_count: holidays.len(),
        holidays,
        early_closes,
        example_sessions,
    }))
}

fn holidays_for(calendar: MarketCalendar, year: i32) -> Vec<Holiday> {
    match calendar {
        MarketCalendar::Continuous => Vec::new(),
        MarketCalendar::Tokyo => aureon_core::tokyo_exchange_holidays(year),
        _ => aureon_core::united_states_holidays(year),
    }
}

/// The first day of the year with full, unshortened hours.
fn first_regular_day(calendar: MarketCalendar, year: i32) -> Option<NaiveDate> {
    let mut day = NaiveDate::from_ymd_opt(year, 1, 1)?;
    for _ in 0..60 {
        let sessions = calendar.sessions_on(day);
        if !sessions.is_empty() && !sessions.iter().any(|session| session.is_early_close) {
            return Some(day);
        }
        day = day.succ_opt()?;
    }
    None
}

fn resolve_calendar(query: &HolidayQuery) -> Result<MarketCalendar, ApiError> {
    if let Some(key) = query.calendar.as_deref().filter(|v| !v.trim().is_empty()) {
        return key
            .parse::<MarketCalendar>()
            .map_err(|_| ApiError::BadRequest(format!("unknown calendar: {key}")));
    }

    let asset_class = query
        .asset_class
        .as_deref()
        .unwrap_or("stock")
        .parse::<AssetClass>()
        .map_err(|_| ApiError::BadRequest("asset_class is invalid".to_string()))?;

    // A symbol without an exchange still resolves, because the catalog knows
    // which venue most tickers belong to.
    let exchange = query.exchange.clone().or_else(|| {
        query
            .symbol
            .as_deref()
            .and_then(|symbol| find_symbol(symbol, None))
            .and_then(|entry| entry.id.exchange.clone())
    });

    Ok(MarketCalendar::for_instrument(
        asset_class,
        exchange.as_deref(),
    ))
}
