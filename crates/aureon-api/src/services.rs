use aureon_core::{decimal_to_f64, AssetClass, Candle, InstrumentId, Quote, Timeframe};
use aureon_data::{
    AnalysisRunRecord, AnalysisRunRepository, BacktestRunRecord, BacktestRunRepository,
    CandleRepository, CandleWriteRequest, EvaluationRunRecord, EvaluationRunRepository,
    InstrumentRepository, PaperAccountRepository, PaperTradeRunRecord, PaperTradeRunRepository,
    PostgresAnalysisRunRepository, PostgresBacktestRunRepository, PostgresCandleRepository,
    PostgresEvaluationRunRepository, PostgresInstrumentRepository, PostgresPaperAccountRepository,
    PostgresPaperTradeRunRepository, PostgresSyncJobRepository, SyncJobItem, SyncJobRecord,
    SyncJobRepository,
};
use aureon_market::{default_market_universe, HistoricalBarsRequest, MarketInstrument};
use aureon_paper_trading::PaperAccount;
use aureon_paper_trading::PaperTradingEngine;
use chrono::{Duration, Utc};
use tracing::info;
use tracing::warn;
use uuid::Uuid;

use crate::{error::ApiError, state::AppState};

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

    Ok(("static".to_string(), default_market_universe()))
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
    let cache_key = quote_cache_key(&instrument);
    {
        let cache = state.quote_cache.lock().await;
        if let Some(entry) = cache.get(&cache_key) {
            if (Utc::now() - entry.fetched_at).num_seconds() <= QUOTE_CACHE_TTL_SECONDS {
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

pub async fn load_paper_account(state: &AppState) -> Result<PaperAccount, ApiError> {
    if let Some(pool) = state.database_pool.as_ref() {
        let repository = PostgresPaperAccountRepository::new(pool.clone());
        match repository.load(state.paper_account_id).await {
            Ok(Some(account)) => return Ok(account),
            Ok(None) => {}
            Err(error) => warn!(error = %error, "failed to load paper account from postgres"),
        }
    }

    Ok(state.paper_account.lock().await.clone())
}

pub async fn save_paper_account(state: &AppState, account: &PaperAccount) -> Result<(), ApiError> {
    if let Some(pool) = state.database_pool.as_ref() {
        let repository = PostgresPaperAccountRepository::new(pool.clone());
        repository
            .save(state.paper_account_id, account)
            .await
            .map_err(|error| ApiError::InternalMessage(error.to_string()))?;
    }

    let mut guard = state.paper_account.lock().await;
    *guard = account.clone();
    Ok(())
}

pub async fn refresh_paper_account_marks(state: &AppState) -> Result<PaperAccount, ApiError> {
    let mut account = load_paper_account(state).await?;
    let Some(position) = account.positions.first().cloned() else {
        return Ok(account);
    };

    let request = historical_request(position.instrument.clone(), Timeframe::M5, 1)?;
    let (_, candles) = load_candles(state, request).await?;
    let Some(last_price) = candles.last().map(|candle| decimal_to_f64(&candle.close)) else {
        return Ok(account);
    };

    PaperTradingEngine::mark_to_market(&mut account, last_price);
    save_paper_account(state, &account).await?;
    Ok(account)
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
