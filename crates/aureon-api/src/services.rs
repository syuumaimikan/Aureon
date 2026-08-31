use aureon_core::{
    currency_for_instrument, decimal_to_f64, AssetClass, Candle, Currency, InstrumentId, Quote,
    Timeframe,
};
use aureon_data::{
    AnalysisRunRecord, AnalysisRunRepository, BacktestRunRecord, BacktestRunRepository,
    CandleRepository, CandleWriteRequest, EvaluationRunRecord, EvaluationRunRepository,
    InstrumentRepository, PaperAccountRepository, PaperTradeRunRecord, PaperTradeRunRepository,
    PostgresAnalysisRunRepository, PostgresBacktestRunRepository, PostgresCandleRepository,
    PostgresEvaluationRunRepository, PostgresInstrumentRepository, PostgresPaperAccountRepository,
    PostgresPaperTradeRunRepository, PostgresSyncJobRepository, SyncJobItem, SyncJobRecord,
    SyncJobRepository,
};
use aureon_market::{
    catalog_as_market_instruments, find_symbol, provider_symbol_for, HistoricalBarsRequest,
    MarketInstrument,
};
use aureon_news::{NewsIntelligence, SymbolNewsBriefing};
use aureon_paper_trading::PaperAccount;
use aureon_paper_trading::PaperTradingEngine;
use aureon_prediction::{scorecard::score, weighting::SkillTable};
use chrono::{Duration, Utc};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::info;
use tracing::warn;
use uuid::Uuid;

use crate::{auth::OptionalAccount, error::ApiError, state::AppState};

pub fn build_instrument(
    symbol: &str,
    asset_class: AssetClass,
    exchange: Option<&str>,
) -> Result<InstrumentId, ApiError> {
    let symbol = symbol.trim();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("symbol is required".to_string()));
    }

    let mut instrument = InstrumentId::new(symbol, asset_class);
    if let Some(exchange) = exchange.filter(|value| !value.trim().is_empty()) {
        instrument = instrument.with_exchange(exchange);
    }
    Ok(instrument)
}

pub fn historical_request(
    instrument: InstrumentId,
    timeframe: Timeframe,
    limit: usize,
) -> Result<HistoricalBarsRequest, ApiError> {
    if !(1..=500).contains(&limit) {
        return Err(ApiError::BadRequest(
            "limit must be between 1 and 500".to_string(),
        ));
    }

    let end = Utc::now();
    let start = end - Duration::seconds(timeframe.bar_duration().num_seconds() * limit as i64);

    Ok(HistoricalBarsRequest {
        instrument,
        timeframe,
        start,
        end,
        limit: Some(limit),
    })
}

pub async fn load_instruments(
    state: &AppState,
) -> Result<(String, Vec<MarketInstrument>), ApiError> {
    if let Some(pool) = state.database_pool.as_ref() {
        let repository = PostgresInstrumentRepository::new(pool.clone());
        match repository.list_all().await {
            Ok(instruments) if !instruments.is_empty() => {
                return Ok(("postgres".to_string(), instruments))
            }
            Ok(_) => {}
            Err(error) => warn!(error = %error, "failed to load instruments from postgres"),
        }
    }

    Ok(("catalog".to_string(), catalog_as_market_instruments()))
}

pub async fn load_active_instruments(
    state: &AppState,
) -> Result<(String, Vec<MarketInstrument>), ApiError> {
    let (source, instruments) = load_instruments(state).await?;
    let active = instruments
        .into_iter()
        .filter(|instrument| instrument.is_active)
        .collect::<Vec<_>>();
    Ok((source, active))
}

const CANDLE_CACHE_TTL_SECONDS: i64 = 15;
const QUOTE_CACHE_TTL_SECONDS: i64 = 5;

/// How long a crypto quote is cached.
///
/// Crypto trades continuously and moves visibly within a second, so a
/// five-second cache makes a live chart look frozen — the number simply does
/// not change between four consecutive reads. An equity quote from a venue
/// that is closed, or that updates on a slower tape, gains nothing from being
/// refetched that often and costs an upstream request each time.
const CRYPTO_QUOTE_CACHE_TTL_SECONDS: i64 = 1;

/// How long a quote for this instrument stays fresh.
fn quote_cache_ttl(instrument: &InstrumentId) -> i64 {
    if matches!(instrument.asset_class, AssetClass::Crypto) {
        CRYPTO_QUOTE_CACHE_TTL_SECONDS
    } else {
        QUOTE_CACHE_TTL_SECONDS
    }
}
/// News changes on the order of minutes and the upstream feeds rate-limit, so
/// briefings are cached far longer than prices.
const NEWS_CACHE_TTL_SECONDS: i64 = 180;

fn candle_cache_key(request: &HistoricalBarsRequest) -> String {
    let time_bucket = request.end.timestamp() / CANDLE_CACHE_TTL_SECONDS;
    format!(
        "{}|{}|{}|{}|{}|{}",
        request.instrument.symbol,
        request.instrument.asset_class,
        request.instrument.exchange.as_deref().unwrap_or(""),
        request.timeframe,
        request.limit.unwrap_or(0),
        time_bucket,
    )
}

fn quote_cache_key(instrument: &InstrumentId) -> String {
    format!(
        "{}|{}|{}",
        instrument.symbol,
        instrument.asset_class,
        instrument.exchange.as_deref().unwrap_or("")
    )
}

pub async fn load_candles(
    state: &AppState,
    request: HistoricalBarsRequest,
) -> Result<(String, Vec<Candle>), ApiError> {
    let cache_key = candle_cache_key(&request);
    {
        let cache = state.candle_cache.lock().await;
        if let Some(entry) = cache.get(&cache_key) {
            if (Utc::now() - entry.fetched_at).num_seconds() <= CANDLE_CACHE_TTL_SECONDS {
                return Ok((entry.source.clone(), entry.candles.clone()));
            }
        }
    }

    if let Some(pool) = state.database_pool.as_ref() {
        let repository = PostgresCandleRepository::new(pool.clone());
        match repository.find_historical(&request).await {
            Ok(candles) if !candles.is_empty() => {
                let result = ("postgres".to_string(), candles);
                let mut cache = state.candle_cache.lock().await;
                cache.insert(
                    cache_key.clone(),
                    crate::state::CachedCandles {
                        fetched_at: Utc::now(),
                        source: result.0.clone(),
                        candles: result.1.clone(),
                    },
                );
                return Ok(result);
            }
            Ok(_) => {}
            Err(error) => warn!(error = %error, "failed to load candles from postgres"),
        }
    }

    let response = state
        .market_data
        .fetch_historical_bars(request)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;

    let result = (
        state.market_data.provider_name().to_string(),
        response.candles,
    );
    let mut cache = state.candle_cache.lock().await;
    cache.insert(
        cache_key,
        crate::state::CachedCandles {
            fetched_at: Utc::now(),
            source: result.0.clone(),
            candles: result.1.clone(),
        },
    );

    Ok(result)
}

pub async fn load_quote(
    state: &AppState,
    instrument: InstrumentId,
) -> Result<(String, Quote), ApiError> {
    // The live feed first, for crypto. It pushes on every trade, where the
    // general provider updates every five to ten seconds -- measured, not
    // assumed. A stale entry reports itself as absent rather than as a price,
    // so a dropped connection falls back here rather than freezing.
    if matches!(instrument.asset_class, AssetClass::Crypto) {
        if let Some(live) = aureon_exchange::binance_pair(&instrument.symbol)
            .and_then(|pair| state.live_prices.quote_for(&pair))
        {
            let quote = Quote {
                timestamp: live.exchange_time,
                // Carried through as sent. No float anywhere on this path.
                bid: live.bid,
                ask: live.ask,
                last_price: live.price,
                volume_24h: None,
            };
            // Named rather than folded into the usual provider label: this is
            // one exchange's price quoted in USDT, not a market consensus in
            // dollars, and a screen should be able to say so.
            return Ok(("binance-live".to_string(), quote));
        }
    }

    let cache_key = quote_cache_key(&instrument);
    {
        let cache = state.quote_cache.lock().await;
        if let Some(entry) = cache.get(&cache_key) {
            if (Utc::now() - entry.fetched_at).num_seconds() <= quote_cache_ttl(&instrument) {
                return Ok((entry.source.clone(), entry.quote.clone()));
            }
        }
    }

    let quote = state
        .market_data
        .fetch_quote(instrument)
        .await
        .map_err(|error| ApiError::BadRequest(error.to_string()))?;

    let result = (state.market_data.provider_name().to_string(), quote);
    let mut cache = state.quote_cache.lock().await;
    cache.insert(
        cache_key,
        crate::state::CachedQuote {
            fetched_at: Utc::now(),
            source: result.0.clone(),
            quote: result.1.clone(),
        },
    );

    Ok(result)
}

pub async fn upsert_instruments(
    state: &AppState,
    instruments: &[MarketInstrument],
) -> Result<(), ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Err(ApiError::ServiceUnavailable(
            "database persistence is not enabled".to_string(),
        ));
    };

    let instrument_repository = PostgresInstrumentRepository::new(pool.clone());
    instrument_repository
        .upsert_many(instruments)
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;

    Ok(())
}

pub async fn sync_candles_to_database(
    state: &AppState,
    instrument: InstrumentId,
    timeframe: Timeframe,
    candles: Vec<Candle>,
) -> Result<(), ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Err(ApiError::ServiceUnavailable(
            "database persistence is not enabled".to_string(),
        ));
    };

    let candle_repository = PostgresCandleRepository::new(pool.clone());
    upsert_instruments(
        state,
        &[MarketInstrument {
            id: instrument.clone(),
            display_name: instrument.symbol.clone(),
            is_active: true,
        }],
    )
    .await?;

    candle_repository
        .insert_many(&CandleWriteRequest {
            instrument,
            timeframe,
            candles,
        })
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;

    Ok(())
}

/// Which demo book a caller's trades belong to.
///
/// One book per account. Before this, every signed-in user shared a single
/// demo balance — one person's practice trade moved everybody else's equity
/// curve, and a "demo and live are separate" guarantee is worth little if
/// demo is not even separate per person.
///
/// Anonymous callers share the deployment-wide book. That is deliberate: it
/// is the one someone gets by opening the app without signing in, and it has
/// to persist across their reloads to be worth anything.
pub fn demo_book_id(state: &AppState, owner: Option<Uuid>) -> String {
    match owner {
        Some(id) => id.to_string(),
        None => state.paper_account_id.to_string(),
    }
}

/// The book for a route that takes an optional caller.
pub fn demo_book_for(state: &AppState, caller: &OptionalAccount) -> String {
    demo_book_id(state, caller.0.as_ref().map(|account| account.id()))
}

pub async fn load_paper_account(state: &AppState, book: &str) -> Result<PaperAccount, ApiError> {
    if let Some(pool) = state.database_pool.as_ref() {
        let repository = PostgresPaperAccountRepository::new(pool.clone());
        match repository.load(book).await {
            Ok(Some(account)) => return Ok(account),
            // No stored book yet: a fresh one, not the shared in-memory book,
            // which would hand a new user somebody else's positions.
            Ok(None) => return Ok(PaperAccount::default()),
            Err(error) => warn!(error = %error, "failed to load paper account from postgres"),
        }
    }

    // Without a database there is only one book to hand out.
    Ok(state.paper_account.lock().await.clone())
}

pub async fn save_paper_account(
    state: &AppState,
    book: &str,
    account: &PaperAccount,
) -> Result<(), ApiError> {
    if let Some(pool) = state.database_pool.as_ref() {
        let repository = PostgresPaperAccountRepository::new(pool.clone());
        repository
            .save(book, account)
            .await
            .map_err(|error| ApiError::InternalMessage(error.to_string()))?;
        return Ok(());
    }

    let mut guard = state.paper_account.lock().await;
    *guard = account.clone();
    Ok(())
}

/// Re-price every open position from a live quote.
///
/// Each position is quoted independently and a failed quote leaves that
/// position on its previous mark rather than failing the whole refresh.
pub async fn refresh_paper_account_marks(
    state: &AppState,
    book: &str,
) -> Result<PaperAccount, ApiError> {
    let mut account = load_paper_account(state, book).await?;
    if account.positions.is_empty() {
        return Ok(account);
    }

    let instruments: Vec<_> = account
        .positions
        .iter()
        .map(|position| position.instrument.clone())
        .collect();

    // Positions were booked in the account's currency, so the marks have to
    // be in it too. Marking a JPY-denominated book at raw dollar prices would
    // report a loss of about 99% on every US holding.
    let base: Currency = account
        .base_currency
        .parse()
        .map_err(ApiError::InternalMessage)?;

    let mut prices = HashMap::new();
    for instrument in instruments {
        if let Ok((_, quote)) = load_quote(state, instrument.clone()).await {
            let price = decimal_to_f64(&quote.last_price);
            if price <= 0.0 {
                continue;
            }
            match price_in_base(state, &instrument, price, base).await {
                Ok((converted, _, _)) => {
                    prices.insert(instrument.symbol.to_ascii_uppercase(), converted);
                }
                Err(error) => {
                    // Left on its previous mark rather than marked at an
                    // unconverted price, which would be a large fictional
                    // move rather than a missing update.
                    warn!(
                        symbol = %instrument.symbol,
                        error = ?error,
                        "could not convert a mark into the account currency;                          keeping the previous mark"
                    );
                }
            }
        }
    }

    if prices.is_empty() {
        return Ok(account);
    }

    PaperTradingEngine::mark_to_market(&mut account, &prices);
    save_paper_account(state, book, &account).await?;
    Ok(account)
}

/// Cached news + social briefing for one instrument.
///
/// Query terms are built from the catalog's localized names when available:
/// searching Google News for "7203" returns noise, but "トヨタ自動車 株価"
/// returns the actual coverage.
pub async fn load_news_briefing(
    state: &AppState,
    instrument: &InstrumentId,
    language: &str,
    limit: usize,
) -> SymbolNewsBriefing {
    let cache_key = format!("{}|{}|{}", instrument.symbol, language, limit);
    {
        let cache = state.news_cache.lock().await;
        if let Some(entry) = cache.get(&cache_key) {
            if (Utc::now() - entry.fetched_at).num_seconds() <= NEWS_CACHE_TTL_SECONDS {
                return entry.briefing.clone();
            }
        }
    }

    let briefing = if state.news_live {
        let catalog_entry = find_symbol(&instrument.symbol, instrument.exchange.as_deref());
        let query = match (catalog_entry, language) {
            (Some(entry), "ja") => format!("{} 株価", entry.display_name_ja),
            (Some(entry), _) => entry.display_name.clone(),
            (None, _) => instrument.symbol.clone(),
        };

        NewsIntelligence::live_briefing(
            &state.news_client,
            &instrument.symbol,
            &provider_symbol_for(instrument),
            &query,
            language,
            limit,
        )
        .await
    } else {
        NewsIntelligence::offline_briefing(&instrument.symbol, limit)
    };

    let mut cache = state.news_cache.lock().await;
    cache.insert(
        cache_key,
        crate::state::CachedBriefing {
            fetched_at: Utc::now(),
            briefing: briefing.clone(),
        },
    );

    briefing
}

pub async fn sync_market_universe(
    state: &AppState,
    timeframe: Timeframe,
    limit: usize,
    max_instruments: usize,
    job_type: &str,
) -> Result<Vec<(MarketInstrument, usize)>, ApiError> {
    let started_at = Utc::now();
    let (_, universe) = load_active_instruments(state).await?;
    let requested_instruments = max_instruments.min(50) as i32;
    let mut synced = Vec::new();

    for market_instrument in universe.into_iter().take(max_instruments.min(50)) {
        let request = historical_request(market_instrument.id.clone(), timeframe, limit)?;
        let response = state
            .market_data
            .fetch_historical_bars(request)
            .await
            .map_err(|error| ApiError::BadRequest(error.to_string()))?;

        let stored_candles = response.candles.len();
        sync_candles_to_database(
            state,
            market_instrument.id.clone(),
            timeframe,
            response.candles,
        )
        .await?;
        synced.push((market_instrument, stored_candles));
    }

    info!(
        timeframe = timeframe.to_string(),
        synced_instruments = synced.len(),
        "completed market universe sync"
    );

    let details = synced
        .iter()
        .map(|(instrument, stored_candles)| SyncJobItem {
            symbol: instrument.id.symbol.clone(),
            asset_class: instrument.id.asset_class.to_string(),
            stored_candles: *stored_candles,
        })
        .collect::<Vec<_>>();

    let _ = record_sync_job(
        state,
        SyncJobRecord {
            id: Uuid::new_v4(),
            job_type: job_type.to_string(),
            status: "completed".to_string(),
            timeframe: timeframe.to_string(),
            requested_limit: limit as i32,
            requested_instruments,
            synced_instruments: synced.len() as i32,
            details,
            error_message: None,
            started_at,
            completed_at: Some(Utc::now()),
        },
    )
    .await;

    Ok(synced)
}

pub async fn record_sync_job(state: &AppState, job: SyncJobRecord) -> Result<(), ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(());
    };

    let repository = PostgresSyncJobRepository::new(pool.clone());
    repository
        .insert(&job)
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;
    Ok(())
}

pub async fn load_recent_sync_jobs(
    state: &AppState,
    limit: usize,
) -> Result<Vec<SyncJobRecord>, ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(Vec::new());
    };

    let repository = PostgresSyncJobRepository::new(pool.clone());
    repository
        .list_recent(limit.min(100))
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))
}

pub async fn record_analysis_run(state: &AppState, run: AnalysisRunRecord) -> Result<(), ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(());
    };

    let repository = PostgresAnalysisRunRepository::new(pool.clone());
    repository
        .insert(&run)
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;
    Ok(())
}

pub async fn load_recent_analysis_runs(
    state: &AppState,
    limit: usize,
) -> Result<Vec<AnalysisRunRecord>, ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(Vec::new());
    };

    let repository = PostgresAnalysisRunRepository::new(pool.clone());
    repository
        .list_recent(limit.min(100))
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))
}

pub async fn record_backtest_run(state: &AppState, run: BacktestRunRecord) -> Result<(), ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(());
    };

    let repository = PostgresBacktestRunRepository::new(pool.clone());
    repository
        .insert(&run)
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;
    Ok(())
}

pub async fn load_recent_backtest_runs(
    state: &AppState,
    limit: usize,
) -> Result<Vec<BacktestRunRecord>, ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(Vec::new());
    };

    let repository = PostgresBacktestRunRepository::new(pool.clone());
    repository
        .list_recent(limit.min(100))
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))
}

pub async fn record_evaluation_run(
    state: &AppState,
    run: EvaluationRunRecord,
) -> Result<(), ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(());
    };

    let repository = PostgresEvaluationRunRepository::new(pool.clone());
    repository
        .insert(&run)
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;
    Ok(())
}

pub async fn load_recent_evaluation_runs(
    state: &AppState,
    limit: usize,
) -> Result<Vec<EvaluationRunRecord>, ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(Vec::new());
    };

    let repository = PostgresEvaluationRunRepository::new(pool.clone());
    repository
        .list_recent(limit.min(100))
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))
}

pub async fn record_paper_trade_run(
    state: &AppState,
    run: PaperTradeRunRecord,
) -> Result<(), ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(());
    };

    let repository = PostgresPaperTradeRunRepository::new(pool.clone());
    repository
        .insert(&run)
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))?;
    Ok(())
}

pub async fn load_recent_paper_trade_runs(
    state: &AppState,
    limit: usize,
) -> Result<Vec<PaperTradeRunRecord>, ApiError> {
    let Some(pool) = state.database_pool.as_ref() else {
        return Ok(Vec::new());
    };

    let repository = PostgresPaperTradeRunRepository::new(pool.clone());
    repository
        .list_recent(state.paper_account_id, limit.min(100))
        .await
        .map_err(|error| ApiError::InternalMessage(error.to_string()))
}

// ---------------------------------------------------------------- alerting

/// What one sweep of an account's instruments produced.
pub struct AlertScanOutcome {
    pub scanned: usize,
    pub raised: Vec<aureon_account::Alert>,
}

/// Check every instrument an account cares about and raise any alerts.
///
/// Favourites and the AI watchlist are both swept, deduplicated, because a
/// user who starred a symbol *and* put it under the AI clearly wants to hear
/// about it once, not twice.
pub async fn scan_account_alerts(
    state: &AppState,
    account: &aureon_account::Account,
) -> AlertScanOutcome {
    use aureon_account::{AlertDetector, AlertKind, MarketSnapshot};

    let settings = &account.settings.alerts;
    let timeframe = account
        .settings
        .ai_timeframe
        .parse::<Timeframe>()
        .unwrap_or(Timeframe::D1);

    // One list: a symbol in both places is watched once.
    let mut targets: Vec<aureon_account::InstrumentRef> = Vec::new();
    for reference in account.favorites.iter().chain(account.ai_watchlist.iter()) {
        if !targets
            .iter()
            .any(|existing| existing.same_instrument(reference))
        {
            targets.push(reference.clone());
        }
    }

    // Only watchlist entries get a forecast. Running the model over every
    // favourite would make starring a symbol quietly expensive, and the
    // watchlist limit exists precisely to bound that cost.
    let forecast_symbols: Vec<String> = account
        .ai_watchlist
        .iter()
        .map(|reference| reference.symbol.to_uppercase())
        .collect();

    let now = Utc::now();
    let mut raised = Vec::new();
    let mut scanned = 0usize;

    for reference in &targets {
        let Ok(instrument) = reference.to_instrument() else {
            continue;
        };

        let lookback = settings.lookback_bars.clamp(2, 400) as usize;
        let Ok(request) = historical_request(instrument.clone(), timeframe, lookback + 5) else {
            continue;
        };
        let Ok((_, candles)) = load_candles(state, request).await else {
            continue;
        };
        if candles.len() < 2 {
            continue;
        }
        scanned += 1;

        let closes: Vec<f64> = candles
            .iter()
            .map(|candle| decimal_to_f64(&candle.close))
            .collect();
        let price = *closes.last().unwrap_or(&0.0);
        let baseline_index = closes.len().saturating_sub(lookback + 1);
        let baseline = closes.get(baseline_index).copied().unwrap_or(price);
        let change = if baseline > 0.0 {
            (price - baseline) / baseline
        } else {
            0.0
        };

        // Forecasts are the expensive half, so they are computed only for the
        // watchlist and only when the account asked for forecast alerts.
        let wants_forecast = settings.notify_on_forecast
            && forecast_symbols.contains(&instrument.symbol.to_uppercase());
        let (forecast_return, forecast_confidence) = if wants_forecast && candles.len() >= 20 {
            let horizon = (timeframe.bar_duration().num_minutes().max(1) as u32) * 5;
            let ensemble = aureon_portfolio::PortfolioEngine::analyze_with_comparison(
                instrument.clone(),
                candles.clone(),
                horizon,
            );
            (
                Some(decimal_to_f64(
                    &ensemble.decision.prediction.expected_return,
                )),
                Some(ensemble.decision.prediction.confidence_score),
            )
        } else {
            (None, None)
        };

        let (display_name, display_name_ja) =
            match aureon_market::find_symbol(&instrument.symbol, instrument.exchange.as_deref()) {
                Some(entry) => (entry.display_name.clone(), entry.display_name_ja.clone()),
                None => (instrument.symbol.clone(), instrument.symbol.clone()),
            };

        let snapshot = MarketSnapshot {
            price,
            change_over_lookback: change,
            forecast_return,
            forecast_confidence,
            display_name,
            display_name_ja,
        };

        // Cooldowns are read from what this account has already been sent.
        // Scoped to this symbol and the longest cooldown the settings allow,
        // so the query stays small however long the inbox grows.
        let window =
            now - chrono::Duration::minutes(i64::from(settings.cooldown_minutes.max(1)) + 1);
        let existing = state
            .notifications
            .recent_for(account.id, &reference.symbol, window)
            .await
            .unwrap_or_default();
        let last_for = |kind: AlertKind| -> Option<chrono::DateTime<Utc>> {
            existing
                .iter()
                .filter(|alert| alert.kind == kind && alert.instrument.same_instrument(reference))
                .map(|alert| alert.triggered_at)
                .max()
        };

        let fired =
            AlertDetector::detect(account.id, reference, settings, &snapshot, last_for, now);
        raised.extend(fired);
    }

    if !raised.is_empty() {
        // Recorded first, then pushed. The inbox is the source of truth; a
        // push that failed is a missed notification, but a push for an alert
        // that was never recorded is one the user cannot go back and read.
        if let Err(error) = state.notifications.insert_alerts(&raised).await {
            tracing::error!(error = %error, "failed to record raised alerts");
            return AlertScanOutcome { scanned, raised };
        }
        deliver_push(state, account, &raised).await;
    }

    AlertScanOutcome { scanned, raised }
}

/// Push newly raised alerts to this account's registered devices.
///
/// Best effort by design. Every failure is logged and moved past: the alert is
/// already in the inbox, and one dead device must not stop the others being
/// notified. A subscription the push service reports as gone is deleted rather
/// than retried — a retry loop against a dead endpoint is how a sender gets
/// rate limited into failing for everyone.
async fn deliver_push(
    state: &AppState,
    account: &aureon_account::Account,
    alerts: &[aureon_account::Alert],
) {
    let Some(sender) = state.push.as_ref() else {
        return;
    };

    let devices = match state.notifications.list_subscriptions(account.id).await {
        Ok(devices) => devices,
        Err(error) => {
            tracing::warn!(error = %error, "could not read push subscriptions");
            return;
        }
    };
    if devices.is_empty() {
        return;
    }

    let japanese = account.settings.language == "ja";

    for alert in alerts {
        let message = aureon_notify::PushMessage::new(
            if japanese {
                &alert.title_ja
            } else {
                &alert.title_en
            },
            if japanese {
                &alert.body_ja
            } else {
                &alert.body_en
            },
        )
        // One notification per symbol on the device: a symbol that moves
        // repeatedly should replace its own notification, not stack ten.
        .with_tag(alert.instrument.symbol.clone())
        .with_url(format!(
            "/?symbol={}&asset_class={}",
            alert.instrument.symbol, alert.instrument.asset_class
        ))
        .with_urgency(aureon_notify::Urgency::High);

        for device in &devices {
            let subscription = aureon_notify::PushSubscription {
                endpoint: device.endpoint.clone(),
                p256dh: device.p256dh.clone(),
                auth: device.auth.clone(),
            };

            match sender.send(&subscription, &message).await {
                Ok(()) => {
                    let _ = state
                        .notifications
                        .touch_subscription(&device.endpoint, Utc::now())
                        .await;
                }
                Err(aureon_notify::NotifyError::Expired) => {
                    tracing::info!(
                        device = %device.device_label,
                        "push subscription is gone; removing it"
                    );
                    let _ = state
                        .notifications
                        .delete_subscription(&device.endpoint)
                        .await;
                }
                Err(error) => {
                    tracing::warn!(
                        error = %error,
                        device = %device.device_label,
                        "push delivery failed"
                    );
                }
            }
        }
    }
}

/// A price table covering the assets an account's history mentions.
///
/// Daily bars: minute data for every asset a user has ever touched, across
/// several years, is a great deal of history to hold — and for a cost-basis
/// figure the daily close is what most sources agree on anyway.
///
/// Requested in chunks because the provider caps a single request, and a
/// crypto history commonly spans several years. `first` is the earliest
/// transaction, so the span fetched is the span actually needed rather than a
/// fixed window that would leave the oldest disposals unpriceable.
///
/// An asset the provider cannot resolve is logged and left out. The tax engine
/// then reports it by name as unresolved, which is more useful than a table
/// that silently contains a wrong number — but the log matters, because the
/// difference between "no such pair" and "the request was malformed" is
/// otherwise invisible.
pub async fn crypto_price_table(
    state: &AppState,
    assets: &[aureon_tax::Asset],
    base: &aureon_tax::Asset,
    first: Option<chrono::DateTime<Utc>>,
) -> aureon_tax::PriceTable {
    use aureon_core::{AssetClass, InstrumentId};
    use aureon_market::HistoricalBarsRequest;

    /// The provider's per-request cap.
    const CHUNK: i64 = 500;

    let mut table =
        aureon_tax::PriceTable::new("market-data").with_resolution(aureon_tax::Resolution::Daily);

    let end = Utc::now();
    // A day of headroom either side, so a transaction on the first or last day
    // still has a close to match against.
    let start = first
        .map(|moment| moment - Duration::days(2))
        .unwrap_or_else(|| end - Duration::days(CHUNK));

    for asset in assets {
        if asset == base {
            continue;
        }

        let instrument = InstrumentId::new(
            format!("{}{}", asset.as_str(), base.as_str()).as_str(),
            AssetClass::Crypto,
        );

        let mut cursor = start;
        let mut inserted = 0usize;

        while cursor < end {
            let window_end = (cursor + Duration::days(CHUNK)).min(end);
            let request = HistoricalBarsRequest {
                instrument: instrument.clone(),
                timeframe: aureon_core::Timeframe::D1,
                start: cursor,
                end: window_end,
                limit: Some(CHUNK as usize),
            };

            match load_candles(state, request).await {
                Ok((_, candles)) => {
                    for candle in candles {
                        table.insert(
                            asset,
                            base,
                            candle.timestamp,
                            rust_decimal::Decimal::from_f64_retain(decimal_to_f64(&candle.close))
                                .unwrap_or_default(),
                        );
                        inserted += 1;
                    }
                }
                Err(error) => {
                    tracing::debug!(
                        asset = asset.as_str(),
                        error = ?error,
                        "no price history for this window"
                    );
                }
            }

            cursor = window_end;
        }

        if inserted == 0 {
            tracing::info!(
                asset = asset.as_str(),
                pair = %instrument.symbol,
                "no price history found; this asset will be reported as unresolved"
            );
        }
    }

    table
}

// ------------------------------------------------------------------ money

/// How many units of `to` one unit of `from` buys.
///
/// # Why this is not optional
///
/// The paper-trading engine is single-currency by construction: every number
/// it touches is already in the account's currency. That property only holds
/// if something converts at the boundary, and this is it. Without it a
/// ¥1,000,000 account buying a $310 share spends ¥310 — an error that appears
/// as profit rather than as a failure, because every individual number stays
/// plausible.
///
/// A missing rate is an error, never a silent 1.0. Treating an unknown rate
/// as parity is the same bug wearing a different hat.
pub async fn fx_rate(state: &AppState, from: Currency, to: Currency) -> Result<f64, ApiError> {
    if from == to {
        return Ok(1.0);
    }

    // Quoted one way round or the other; the market publishes USDJPY, not
    // JPYUSD, so the inverse is taken rather than a second symbol invented.
    let direct = format!("{}{}", from.code(), to.code());
    if let Ok(rate) = fx_pair_rate(state, &direct).await {
        return Ok(rate);
    }

    let inverse = format!("{}{}", to.code(), from.code());
    let rate = fx_pair_rate(state, &inverse).await?;
    if rate <= 0.0 || !rate.is_finite() {
        return Err(ApiError::ServiceUnavailable(format!(
            "the {inverse} rate came back as {rate}, which cannot be inverted"
        )));
    }
    Ok(1.0 / rate)
}

async fn fx_pair_rate(state: &AppState, pair: &str) -> Result<f64, ApiError> {
    let instrument = InstrumentId {
        symbol: pair.to_string(),
        asset_class: AssetClass::Forex,
        exchange: None,
    };

    let (_, quote) = load_quote(state, instrument).await?;
    // The mid, not the last trade: an FX conversion is a valuation, and the
    // spread on a retail forex feed is wide enough that picking a side would
    // quietly bias every converted figure the same way.
    let mid = (quote.bid + quote.ask) / rust_decimal::Decimal::from(2);
    let rate = decimal_to_f64(&mid);

    if rate <= 0.0 || !rate.is_finite() {
        return Err(ApiError::ServiceUnavailable(format!(
            "no usable {pair} rate is available"
        )));
    }
    Ok(rate)
}

/// Convert a price quoted in an instrument's own currency into `base`.
///
/// The instrument's currency is derived from its exchange, not assumed. An
/// instrument whose venue this build does not recognise is refused rather
/// than passed through at parity, because passing it through would book a
/// position at the wrong scale and report the difference as a gain.
pub async fn price_in_base(
    state: &AppState,
    instrument: &InstrumentId,
    price: f64,
    base: Currency,
) -> Result<(f64, f64, Currency), ApiError> {
    let quoted = currency_for_instrument(instrument).ok_or_else(|| {
        ApiError::BadRequest(format!(
            "cannot tell what currency {} is quoted in, so it cannot be \
             traded in a {} account. Its exchange ({}) is not one this build \
             recognises.",
            instrument.symbol,
            base.code(),
            instrument.exchange.as_deref().unwrap_or("none given"),
        ))
    })?;

    let rate = fx_rate(state, quoted, base).await?;
    Ok((price * rate, rate, quoted))
}

/// How long a set of model standings is reused.
///
/// Scoring every model over its ledger is a database sweep, and the answer
/// only changes when a forecast horizon closes — which for daily forecasts is
/// once a day. Recomputing per request would put a full table scan behind
/// every chart load for a number that had not moved.
const SKILL_CACHE_SECONDS: i64 = 900;

/// How many past forecasts per model the standings are computed from.
const SKILL_WINDOW: i64 = 2_000;

/// The measured standing of every model, cached.
///
/// Returns an empty table — meaning "use the regime prior unchanged" — when
/// nothing is being recorded, which is the case whenever persistence is off.
/// That is deliberately indistinguishable from "no model has a record yet":
/// in both cases there is nothing measured, and inventing an adjustment from
/// nothing is the failure to avoid.
pub async fn model_skills(state: &Arc<AppState>) -> SkillTable {
    {
        let cached = state.model_skills.lock().await;
        if let Some(computed_at) = cached.computed_at {
            if (Utc::now() - computed_at).num_seconds() < SKILL_CACHE_SECONDS {
                return cached.table.clone();
            }
        }
    }

    let Ok(models) = state.predictions.models().await else {
        return SkillTable::default();
    };

    let mut cards = Vec::with_capacity(models.len());
    for model in &models {
        match state.predictions.for_model(model, SKILL_WINDOW).await {
            Ok(history) => cards.push(score(model, &history)),
            // One model failing to load must not discard the standings of the
            // others; the ensemble simply uses the prior for that one.
            Err(error) => warn!(model = %model, error = %error, "could not score a model"),
        }
    }

    let table = SkillTable::from_scorecards(&cards);
    let mut cached = state.model_skills.lock().await;
    *cached = crate::state::CachedSkills {
        computed_at: Some(Utc::now()),
        table: table.clone(),
    };
    table
}
