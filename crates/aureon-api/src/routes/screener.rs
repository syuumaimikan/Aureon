//! The market screener and the AI market scanner.
//!
//! One module because they share the expensive part. Both need a metric set
//! per instrument, and a metric set needs that instrument's candles — so a
//! run over the whole catalog is hundreds of upstream requests. Three things
//! keep that bounded:
//!
//! 1. **The universe is capped.** A venue or sector narrows it, and a hard
//!    ceiling applies regardless. An uncapped screen would let one query
//!    fan out across the entire catalog on every keystroke.
//! 2. **Fetches are concurrent but limited.** Sequential would take minutes;
//!    unlimited would open hundreds of sockets at a provider that will
//!    rate-limit or ban for it.
//! 3. **The candle cache is shared with every other route.** A screen run
//!    after a chart has been open costs far less than the first one.
//!
//! An instrument whose candles cannot be fetched is *reported*, not silently
//! dropped. A screen that quietly returns nine names because six failed looks
//! identical to one where six did not qualify, and the difference matters.

use std::{str::FromStr, sync::Arc};

use aureon_core::{decimal_to_f64, AssetClass, Candle, InstrumentId, Timeframe};
use aureon_market::universe;
use aureon_screener::{
    compute_metrics,
    scan::{correlation, ScanSettings, ScanSignal},
    screen::{self, Comparison, Criterion, ScreenRequest},
    InstrumentMetrics, MetricField,
};
use axum::{
    extract::{Query, State},
    Json,
};
use futures_util::stream::{FuturesUnordered, StreamExt};
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::{
    error::ApiError,
    services::{historical_request, load_candles},
    state::AppState,
};

/// The most instruments one run will look at.
///
/// The catalog is around 280 entries. Screening all of them cold is 280
/// upstream requests, which is minutes and a likely rate-limit. A venue or
/// sector filter is the intended way to narrow; this is the backstop.
const MAX_UNIVERSE: usize = 120;

/// How many candle fetches run at once.
///
/// Eight is comfortably inside what a public provider tolerates and turns a
/// cold hundred-instrument run from minutes into seconds. Raising it trades
/// latency for the risk of being throttled, which costs far more.
const FETCH_CONCURRENCY: usize = 8;

/// Bars fetched per instrument.
///
/// Enough for a 52-period Ichimoku span and a 20-bar relative volume with
/// room to spare, and no more — every extra bar is bandwidth times the
/// universe size.
const BARS: usize = 150;

#[derive(Debug, Deserialize)]
pub struct ScreenerQuery {
    /// `tse`, `us`, `crypto`, and so on. Absent screens every venue.
    pub venue: Option<String>,
    pub sector: Option<String>,
    #[serde(default = "default_timeframe")]
    pub timeframe: String,
    /// `field:comparison:value`, comma-separated — `rsi:lt:30,relative_volume:gt:2`.
    #[serde(default)]
    pub filters: String,
    pub sort_by: Option<String>,
    #[serde(default)]
    pub ascending: bool,
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// How many instruments to examine before filtering.
    #[serde(default = "default_universe")]
    pub universe: usize,
}

fn default_timeframe() -> String {
    "d1".to_string()
}
fn default_limit() -> usize {
    40
}
fn default_universe() -> usize {
    60
}

#[derive(Debug, Serialize)]
pub struct ScreenerRow {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub display_name: String,
    pub display_name_ja: String,
    pub sector: Option<String>,
    pub metrics: InstrumentMetrics,
}

#[derive(Debug, Serialize)]
pub struct ScreenerResponse {
    pub timeframe: String,
    /// How many instruments were examined.
    pub examined: usize,
    /// How many passed every filter, before the display limit.
    pub matched: usize,
    /// The criteria as the server understood them, echoed so a client can
    /// show what actually ran rather than what it meant to ask.
    pub criteria: Vec<String>,
    pub rows: Vec<ScreenerRow>,
    /// Instruments whose data could not be fetched. Reported rather than
    /// dropped: a short result set from failures looks exactly like a short
    /// one from a strict filter.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable: Vec<String>,
    /// Fields a client can filter and sort on, so a menu need not hard-code
    /// this list and drift from it.
    pub fields: Vec<&'static str>,
}

#[derive(Debug, Deserialize)]
pub struct ScannerQuery {
    pub venue: Option<String>,
    pub sector: Option<String>,
    #[serde(default = "default_timeframe")]
    pub timeframe: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default = "default_universe")]
    pub universe: usize,
    /// The instrument whose returns correlation is measured against. Defaults
    /// to the venue's own index, because "has decoupled from the market" is
    /// only a statement relative to a market.
    pub benchmark: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ScannerRow {
    pub symbol: String,
    pub asset_class: String,
    pub exchange: Option<String>,
    pub display_name: String,
    pub display_name_ja: String,
    pub sector: Option<String>,
    /// The strongest signal's severity, which is what the board is ranked by.
    pub severity: f64,
    pub signals: Vec<ScanSignal>,
    pub metrics: InstrumentMetrics,
}

#[derive(Debug, Serialize)]
pub struct ScannerResponse {
    pub timeframe: String,
    pub examined: usize,
    /// The benchmark correlation was measured against, when one was resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benchmark: Option<String>,
    pub settings: ScanSettings,
    pub rows: Vec<ScannerRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable: Vec<String>,
    /// Restated on every response rather than left to the client: a board of
    /// unusual instruments reads as a list of suggestions unless it says
    /// plainly that it is not one.
    pub disclaimer: &'static str,
}

const SCANNER_DISCLAIMER: &str =
    "These are statistical observations, not recommendations. An unusual \
     reading is a reason to investigate, not a view on where a price is going.";

/// Parse `field:comparison:value` specs.
///
/// A malformed spec is an error rather than a skip. Skipping would silently
/// widen the screen — the user would get results that do not satisfy the
/// filter they typed, with nothing to indicate why.
fn parse_criteria(raw: &str) -> Result<Vec<Criterion>, ApiError> {
    raw.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut pieces = part.split(':');
            let field = pieces.next().unwrap_or_default();
            let comparison = pieces.next().unwrap_or_default();
            let value = pieces.next().unwrap_or_default();

            Ok(Criterion {
                field: MetricField::from_str(field).map_err(ApiError::BadRequest)?,
                comparison: Comparison::from_str(comparison).map_err(ApiError::BadRequest)?,
                value: value
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| ApiError::BadRequest(format!("'{value}' is not a number")))?,
            })
        })
        .collect()
}

/// The catalog entries a request covers.
fn universe_for(
    venue: Option<&str>,
    sector: Option<&str>,
    cap: usize,
) -> Vec<&'static universe::CatalogEntry> {
    let cap = cap.clamp(1, MAX_UNIVERSE);
    universe::full_catalog()
        .iter()
        .filter(|entry| entry.is_active)
        .filter(|entry| match venue {
            Some(wanted) => entry.venue.as_str().eq_ignore_ascii_case(wanted),
            None => true,
        })
        .filter(|entry| match sector {
            Some(wanted) => entry
                .sector
                .as_deref()
                .is_some_and(|value| value.eq_ignore_ascii_case(wanted)),
            None => true,
        })
        .take(cap)
        .collect()
}

/// Bars per year for a timeframe, so volatility is annualised correctly.
///
/// Crypto never closes; equities trade about 252 days. Using one figure for
/// both misstates volatility by around 20%, silently.
fn periods_per_year(timeframe: Timeframe, asset_class: AssetClass) -> f64 {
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

/// Candles for a whole universe, fetched with bounded concurrency.
///
/// Returns what succeeded alongside what did not, so the caller can say so.
async fn gather_candles(
    state: &Arc<AppState>,
    entries: &[&'static universe::CatalogEntry],
    timeframe: Timeframe,
) -> (
    Vec<(&'static universe::CatalogEntry, Vec<Candle>)>,
    Vec<String>,
) {
    let mut gathered = Vec::with_capacity(entries.len());
    let mut unavailable = Vec::new();
    let mut pending = FuturesUnordered::new();
    let mut next = 0usize;

    // A sliding window rather than a chunked loop: chunking makes every batch
    // wait for its slowest member, and one slow instrument would stall seven
    // idle slots.
    loop {
        while pending.len() < FETCH_CONCURRENCY && next < entries.len() {
            let entry = entries[next];
            next += 1;
            let state = Arc::clone(state);
            pending.push(async move {
                let request = match historical_request(entry.id.clone(), timeframe, BARS) {
                    Ok(request) => request,
                    Err(error) => {
                        debug!(symbol = %entry.id.symbol, ?error, "cannot build a bars request");
                        return (entry, None);
                    }
                };
                match load_candles(&state, request).await {
                    Ok((_, candles)) => (entry, Some(candles)),
                    Err(error) => {
                        debug!(symbol = %entry.id.symbol, ?error, "no candles for the screen");
                        (entry, None)
                    }
                }
            });
        }

        let Some((entry, result)) = pending.next().await else {
            break;
        };

        match result {
            Some(candles) if !candles.is_empty() => gathered.push((entry, candles)),
            _ => unavailable.push(entry.id.symbol.clone()),
        }
    }

    (gathered, unavailable)
}

/// Simple returns between consecutive closes.
fn returns_of(candles: &[Candle]) -> Vec<f64> {
    candles
        .iter()
        .map(|candle| decimal_to_f64(&candle.close))
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|pair| pair[0].abs() > f64::EPSILON)
        .map(|pair| (pair[1] - pair[0]) / pair[0])
        .filter(|value| value.is_finite())
        .collect()
}

pub async fn run_screen(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ScreenerQuery>,
) -> Result<Json<ScreenerResponse>, ApiError> {
    let timeframe = Timeframe::from_str(&query.timeframe)
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;

    let criteria = parse_criteria(&query.filters)?;
    let sort_by = query
        .sort_by
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(MetricField::from_str)
        .transpose()
        .map_err(ApiError::BadRequest)?;

    let request = ScreenRequest {
        criteria,
        sort_by,
        ascending: query.ascending,
        // Everything the screen reads needs a window; below sixty bars the
        // longer figures are missing and the instrument would be ranked on
        // the short ones alone.
        minimum_observations: aureon_screener::metrics::MINIMUM_BARS,
    };

    let entries = universe_for(
        query.venue.as_deref(),
        query.sector.as_deref(),
        query.universe,
    );
    let (gathered, unavailable) = gather_candles(&state, &entries, timeframe).await;
    let examined = gathered.len();

    let mut rows: Vec<ScreenerRow> = gathered
        .into_iter()
        .filter_map(|(entry, candles)| {
            let annualiser = periods_per_year(timeframe, entry.id.asset_class);
            let metrics = compute_metrics(&candles, annualiser)?;
            screen::matches(&request, &metrics).then(|| ScreenerRow {
                symbol: entry.id.symbol.clone(),
                asset_class: entry.id.asset_class.to_string(),
                exchange: entry.id.exchange.clone(),
                display_name: entry.display_name.clone(),
                display_name_ja: entry.display_name_ja.clone(),
                sector: entry.sector.clone(),
                metrics,
            })
        })
        .collect();

    let matched = rows.len();
    screen::sort_rows(&request, &mut rows, |row| &row.metrics);
    rows.truncate(query.limit.clamp(1, 200));

    Ok(Json(ScreenerResponse {
        timeframe: timeframe.to_string(),
        examined,
        matched,
        criteria: request.criteria.iter().map(Criterion::describe).collect(),
        rows,
        unavailable,
        fields: MetricField::all()
            .into_iter()
            .map(|field| field.as_str())
            .collect(),
    }))
}

pub async fn run_scan(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ScannerQuery>,
) -> Result<Json<ScannerResponse>, ApiError> {
    let timeframe = Timeframe::from_str(&query.timeframe)
        .map_err(|_| ApiError::BadRequest("timeframe is invalid".to_string()))?;

    let entries = universe_for(
        query.venue.as_deref(),
        query.sector.as_deref(),
        query.universe,
    );
    let (gathered, unavailable) = gather_candles(&state, &entries, timeframe).await;

    // The benchmark's own returns, fetched once. Without one, correlation
    // breaks are simply not reported — "has decoupled from the market" is
    // meaningless without a market to decouple from, and inventing a proxy
    // would produce a signal about the proxy.
    let benchmark_id = benchmark_for(query.benchmark.as_deref(), query.venue.as_deref());
    let benchmark_returns = match benchmark_id.as_ref() {
        Some(id) => match historical_request(id.clone(), timeframe, BARS) {
            Ok(request) => load_candles(&state, request)
                .await
                .ok()
                .map(|(_, candles)| returns_of(&candles)),
            Err(_) => None,
        },
        None => None,
    };

    let settings = ScanSettings::default();
    let examined = gathered.len();

    let mut rows: Vec<ScannerRow> = gathered
        .into_iter()
        .filter_map(|(entry, candles)| {
            let annualiser = periods_per_year(timeframe, entry.id.asset_class);
            let metrics = compute_metrics(&candles, annualiser)?;

            // Long window against short: the break is the *change* in the
            // relationship, so one figure alone cannot show it.
            let benchmark_correlation = benchmark_returns.as_ref().and_then(|benchmark| {
                let own = returns_of(&candles);
                let long = correlation(&own, benchmark, 120)?;
                let recent = correlation(&own, benchmark, 20)?;
                Some((long, recent))
            });

            let signals = aureon_screener::scan(&metrics, &settings, benchmark_correlation);
            if signals.is_empty() {
                return None;
            }

            Some(ScannerRow {
                symbol: entry.id.symbol.clone(),
                asset_class: entry.id.asset_class.to_string(),
                exchange: entry.id.exchange.clone(),
                display_name: entry.display_name.clone(),
                display_name_ja: entry.display_name_ja.clone(),
                sector: entry.sector.clone(),
                severity: signals
                    .first()
                    .map(|signal| signal.severity)
                    .unwrap_or_default(),
                signals,
                metrics,
            })
        })
        .collect();

    rows.sort_by(|left, right| {
        right
            .severity
            .partial_cmp(&left.severity)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows.truncate(query.limit.clamp(1, 200));

    Ok(Json(ScannerResponse {
        timeframe: timeframe.to_string(),
        examined,
        benchmark: benchmark_id.map(|id| id.symbol),
        settings,
        rows,
        unavailable,
        disclaimer: SCANNER_DISCLAIMER,
    }))
}

/// The index a venue's instruments are measured against.
///
/// Resolved through the catalog so a benchmark that is not a real instrument
/// cannot be fetched. An unknown name yields `None` and correlation breaks
/// are skipped, rather than the whole scan failing over a benchmark that is
/// incidental to every other signal it produces.
fn benchmark_for(requested: Option<&str>, venue: Option<&str>) -> Option<InstrumentId> {
    if let Some(symbol) = requested.map(str::trim).filter(|value| !value.is_empty()) {
        return universe::find_symbol(symbol, None).map(|entry| entry.id.clone());
    }

    // Catalog symbols, not provider ones: the adapter maps `N225` to whatever
    // the feed calls it, and hard-coding a provider's spelling here would tie
    // the scanner to one data source.
    let default_symbol = match venue.map(str::to_ascii_lowercase).as_deref() {
        Some("tse") => "N225",
        Some("us") => "SPX",
        Some("crypto") => "BTC",
        // Without a venue the universe spans several markets, and one index
        // is not the benchmark for all of them.
        _ => return None,
    };

    universe::find_symbol(default_symbol, None).map(|entry| entry.id.clone())
}

#[cfg(test)]
mod tests {
    use super::{benchmark_for, parse_criteria, periods_per_year, universe_for, MAX_UNIVERSE};
    use aureon_core::{AssetClass, Timeframe};
    use aureon_screener::screen::Comparison;
    use aureon_screener::MetricField;

    #[test]
    fn a_filter_spec_parses_into_criteria() {
        let criteria = parse_criteria("rsi:lt:30,relative_volume:gt:2.5").unwrap();
        assert_eq!(criteria.len(), 2);
        assert_eq!(criteria[0].field, MetricField::Rsi);
        assert_eq!(criteria[0].comparison, Comparison::LessThan);
        assert_eq!(criteria[1].value, 2.5);
    }

    #[test]
    fn an_empty_filter_string_is_an_empty_screen_not_an_error() {
        assert!(parse_criteria("").unwrap().is_empty());
        assert!(parse_criteria("  , ,").unwrap().is_empty());
    }

    #[test]
    fn a_malformed_spec_fails_rather_than_being_skipped() {
        // Skipping would silently widen the screen: the user would get rows
        // that do not satisfy the filter they typed, with nothing to say why.
        assert!(parse_criteria("rsi:lt").is_err());
        assert!(parse_criteria("moon_phase:lt:3").is_err());
        assert!(parse_criteria("rsi:sideways:30").is_err());
        assert!(parse_criteria("rsi:lt:thirty").is_err());
    }

    #[test]
    fn the_universe_is_capped_however_large_a_number_is_asked_for() {
        // An uncapped screen is hundreds of upstream requests per query.
        let entries = universe_for(None, None, usize::MAX);
        assert!(entries.len() <= MAX_UNIVERSE);
        assert!(!entries.is_empty());
    }

    #[test]
    fn a_venue_narrows_the_universe_to_that_venue() {
        let tse = universe_for(Some("tse"), None, 200);
        assert!(!tse.is_empty());
        assert!(tse.iter().all(|entry| entry.venue.as_str() == "tse"));
    }

    #[test]
    fn a_sector_narrows_it_further_and_an_unknown_one_yields_nothing() {
        let all_tse = universe_for(Some("tse"), None, 200).len();
        let sector = universe_for(Some("tse"), Some("Automobile"), 200);
        assert!(!sector.is_empty());
        assert!(sector.len() < all_tse);
        assert!(universe_for(None, Some("Interpretive Dance"), 200).is_empty());
    }

    #[test]
    fn a_venue_resolves_to_its_own_index() {
        // "Decoupled from the market" needs a market, and the market a Tokyo
        // listing is measured against is not the one a US listing is.
        let tokyo = benchmark_for(None, Some("tse")).expect("TSE has a benchmark");
        let us = benchmark_for(None, Some("us")).expect("US has a benchmark");
        assert_ne!(tokyo.symbol, us.symbol);
    }

    #[test]
    fn a_mixed_universe_has_no_single_benchmark() {
        // One index is not the benchmark for every market at once, so the
        // signal is skipped rather than measured against an arbitrary proxy.
        assert!(benchmark_for(None, None).is_none());
    }

    #[test]
    fn an_unknown_benchmark_is_declined_rather_than_fetched() {
        // Resolved through the catalog, so a name that is not an instrument
        // cannot become a request.
        assert!(benchmark_for(Some("NOT_A_TICKER"), Some("us")).is_none());
    }

    #[test]
    fn crypto_is_annualised_over_every_day_of_the_year() {
        assert_eq!(periods_per_year(Timeframe::D1, AssetClass::Crypto), 365.0);
        assert_eq!(periods_per_year(Timeframe::D1, AssetClass::Stock), 252.0);
    }
}
