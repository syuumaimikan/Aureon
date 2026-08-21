use async_trait::async_trait;
use aureon_backtest::BacktestResult;
use aureon_core::{AssetClass, Candle, InstrumentId};
use aureon_market::{HistoricalBarsRequest, MarketInstrument};
use aureon_paper_trading::PaperAccount;
use aureon_portfolio::SignalDecision;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{types::Json, FromRow, PgPool, QueryBuilder};

use crate::{
    error::{DataError, Result},
    repository::{
        AnalysisRunRecord, AnalysisRunRepository, BacktestRunRecord, BacktestRunRepository,
        CandleRepository, CandleWriteRequest, EvaluationRunRecord, EvaluationRunRepository,
        InstrumentRepository, PaperAccountRepository, PaperTradeRunRecord, PaperTradeRunRepository,
        SyncJobItem, SyncJobRecord, SyncJobRepository,
    },
};

#[derive(Clone)]
pub struct PostgresInstrumentRepository {
    pool: PgPool,
}

impl PostgresInstrumentRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Clone)]
pub struct PostgresCandleRepository {
    pool: PgPool,
}

impl PostgresCandleRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Clone)]
pub struct PostgresPaperAccountRepository {
    pool: PgPool,
}

impl PostgresPaperAccountRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Clone)]
pub struct PostgresSyncJobRepository {
    pool: PgPool,
}

impl PostgresSyncJobRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Clone)]
pub struct PostgresPaperTradeRunRepository {
    pool: PgPool,
}

impl PostgresPaperTradeRunRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Clone)]
pub struct PostgresAnalysisRunRepository {
    pool: PgPool,
}

impl PostgresAnalysisRunRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Clone)]
pub struct PostgresBacktestRunRepository {
    pool: PgPool,
}

impl PostgresBacktestRunRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Clone)]
pub struct PostgresEvaluationRunRepository {
    pool: PgPool,
}

impl PostgresEvaluationRunRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct InstrumentRow {
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    display_name: String,
    is_active: bool,
}

impl TryFrom<InstrumentRow> for MarketInstrument {
    type Error = DataError;

    fn try_from(row: InstrumentRow) -> Result<Self> {
        let asset_class = row.asset_class.parse::<AssetClass>().map_err(|_| {
            DataError::Conversion("invalid asset_class in instruments row".to_string())
        })?;

        Ok(MarketInstrument {
            id: InstrumentId {
                symbol: row.symbol,
                asset_class,
                exchange: row.exchange,
            },
            display_name: row.display_name,
            is_active: row.is_active,
        })
    }
}

#[derive(Debug, FromRow)]
struct CandleRow {
    timestamp: DateTime<Utc>,
    open: Decimal,
    high: Decimal,
    low: Decimal,
    close: Decimal,
    volume: Decimal,
}

#[derive(Debug, FromRow)]
struct PaperAccountRow {
    state: Json<PaperAccount>,
}

#[derive(Debug, FromRow)]
struct SyncJobRow {
    id: uuid::Uuid,
    job_type: String,
    status: String,
    timeframe: String,
    requested_limit: i32,
    requested_instruments: i32,
    synced_instruments: i32,
    details: Json<Vec<SyncJobItem>>,
    error_message: Option<String>,
    started_at: DateTime<Utc>,
    completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct PaperTradeRunRow {
    id: uuid::Uuid,
    account_id: String,
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    timeframe: String,
    horizon_minutes: i32,
    candle_count: i32,
    source: String,
    decision: Json<SignalDecision>,
    account_snapshot: Json<PaperAccount>,
    created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct AnalysisRunRow {
    id: uuid::Uuid,
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    timeframe: String,
    horizon_minutes: i32,
    candle_count: i32,
    source: String,
    decision: Json<SignalDecision>,
    created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct BacktestRunRow {
    id: uuid::Uuid,
    symbol: String,
    asset_class: String,
    exchange: Option<String>,
    timeframe: String,
    horizon_minutes: i32,
    candle_count: i32,
    source: String,
    result: Json<BacktestResult>,
    created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct EvaluationRunRow {
    id: uuid::Uuid,
    evaluation_type: String,
    scope: String,
    request: Json<serde_json::Value>,
    result: Json<serde_json::Value>,
    created_at: DateTime<Utc>,
}

impl From<CandleRow> for Candle {
    fn from(row: CandleRow) -> Self {
        Self {
            timestamp: row.timestamp,
            open: row.open,
            high: row.high,
            low: row.low,
            close: row.close,
            volume: row.volume,
        }
    }
}

impl From<SyncJobRow> for SyncJobRecord {
    fn from(row: SyncJobRow) -> Self {
        Self {
            id: row.id,
            job_type: row.job_type,
            status: row.status,
            timeframe: row.timeframe,
            requested_limit: row.requested_limit,
            requested_instruments: row.requested_instruments,
            synced_instruments: row.synced_instruments,
            details: row.details.0,
            error_message: row.error_message,
            started_at: row.started_at,
            completed_at: row.completed_at,
        }
    }
}

impl TryFrom<PaperTradeRunRow> for PaperTradeRunRecord {
    type Error = DataError;

    fn try_from(row: PaperTradeRunRow) -> Result<Self> {
        let asset_class = row.asset_class.parse::<AssetClass>().map_err(|_| {
            DataError::Conversion("invalid asset_class in paper trade run".to_string())
        })?;

        Ok(Self {
            id: row.id,
            account_id: row.account_id,
            instrument: InstrumentId {
                symbol: row.symbol,
                asset_class,
                exchange: row.exchange,
            },
            timeframe: row.timeframe,
            horizon_minutes: row.horizon_minutes,
            candle_count: row.candle_count,
            source: row.source,
            decision: row.decision.0,
            account_snapshot: row.account_snapshot.0,
            created_at: row.created_at,
        })
    }
}

impl TryFrom<AnalysisRunRow> for AnalysisRunRecord {
    type Error = DataError;

    fn try_from(row: AnalysisRunRow) -> Result<Self> {
        let asset_class = row.asset_class.parse::<AssetClass>().map_err(|_| {
            DataError::Conversion("invalid asset_class in analysis run".to_string())
        })?;

        Ok(Self {
            id: row.id,
            instrument: InstrumentId {
                symbol: row.symbol,
                asset_class,
                exchange: row.exchange,
            },
            timeframe: row.timeframe,
            horizon_minutes: row.horizon_minutes,
            candle_count: row.candle_count,
            source: row.source,
            decision: row.decision.0,
            created_at: row.created_at,
        })
    }
}

impl TryFrom<BacktestRunRow> for BacktestRunRecord {
    type Error = DataError;

    fn try_from(row: BacktestRunRow) -> Result<Self> {
        let asset_class = row.asset_class.parse::<AssetClass>().map_err(|_| {
            DataError::Conversion("invalid asset_class in backtest run".to_string())
        })?;

        Ok(Self {
            id: row.id,
            instrument: InstrumentId {
                symbol: row.symbol,
                asset_class,
                exchange: row.exchange,
            },
            timeframe: row.timeframe,
            horizon_minutes: row.horizon_minutes,
            candle_count: row.candle_count,
            source: row.source,
            result: row.result.0,
            created_at: row.created_at,
        })
    }
}

impl From<EvaluationRunRow> for EvaluationRunRecord {
    fn from(row: EvaluationRunRow) -> Self {
        Self {
            id: row.id,
            evaluation_type: row.evaluation_type,
            scope: row.scope,
            request: row.request.0,
            result: row.result.0,
            created_at: row.created_at,
        }
    }
}

#[async_trait]
impl InstrumentRepository for PostgresInstrumentRepository {
    async fn upsert_many(&self, instruments: &[MarketInstrument]) -> Result<()> {
        if instruments.is_empty() {
            return Ok(());
        }

        let mut query_builder = QueryBuilder::new(
            "INSERT INTO instruments (symbol, asset_class, exchange, display_name, is_active) ",
        );

        query_builder.push_values(instruments, |mut builder, instrument| {
            builder
                .push_bind(&instrument.id.symbol)
                .push_bind(instrument.id.asset_class.to_string())
                .push_bind(instrument.id.exchange.clone())
                .push_bind(&instrument.display_name)
                .push_bind(instrument.is_active);
        });

        query_builder.push(
            " ON CONFLICT (symbol, asset_class, exchange) DO UPDATE SET \
            display_name = EXCLUDED.display_name, \
            is_active = EXCLUDED.is_active, \
            updated_at = NOW()",
        );

        query_builder.build().execute(&self.pool).await?;
        Ok(())
    }

    async fn list_all(&self) -> Result<Vec<MarketInstrument>> {
        let rows = sqlx::query_as::<_, InstrumentRow>(
            "SELECT symbol, asset_class, exchange, display_name, is_active \
             FROM instruments \
             ORDER BY asset_class, symbol",
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(TryInto::try_into).collect()
    }
}

#[async_trait]
impl CandleRepository for PostgresCandleRepository {
    async fn insert_many(&self, request: &CandleWriteRequest) -> Result<()> {
        if request.candles.is_empty() {
            return Ok(());
        }

        let mut query_builder = QueryBuilder::new(
            "INSERT INTO candles (symbol, asset_class, exchange, timeframe, timestamp, open, high, low, close, volume) ",
        );

        query_builder.push_values(&request.candles, |mut builder, candle| {
            builder
                .push_bind(&request.instrument.symbol)
                .push_bind(request.instrument.asset_class.to_string())
                .push_bind(request.instrument.exchange.clone())
                .push_bind(request.timeframe.to_string())
                .push_bind(candle.timestamp)
                .push_bind(candle.open)
                .push_bind(candle.high)
                .push_bind(candle.low)
                .push_bind(candle.close)
                .push_bind(candle.volume);
        });

        query_builder.push(
            " ON CONFLICT (symbol, asset_class, exchange, timeframe, timestamp) DO UPDATE SET \
            open = EXCLUDED.open, \
            high = EXCLUDED.high, \
            low = EXCLUDED.low, \
            close = EXCLUDED.close, \
            volume = EXCLUDED.volume",
        );

        query_builder.build().execute(&self.pool).await?;
        Ok(())
    }

    async fn find_historical(&self, request: &HistoricalBarsRequest) -> Result<Vec<Candle>> {
        let limit: i64 = request.limit.unwrap_or(500).try_into().map_err(|_| {
            DataError::InvalidRecord("historical request limit exceeded i64 range".to_string())
        })?;

        let rows = sqlx::query_as::<_, CandleRow>(
            "SELECT timestamp, open, high, low, close, volume \
             FROM candles \
             WHERE symbol = $1 \
               AND asset_class = $2 \
               AND (exchange IS NOT DISTINCT FROM $3) \
               AND timeframe = $4 \
               AND timestamp >= $5 \
               AND timestamp <= $6 \
             ORDER BY timestamp ASC \
             LIMIT $7",
        )
        .bind(&request.instrument.symbol)
        .bind(request.instrument.asset_class.to_string())
        .bind(request.instrument.exchange.clone())
        .bind(request.timeframe.to_string())
        .bind(request.start)
        .bind(request.end)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Into::into).collect())
    }
}

#[async_trait]
impl PaperAccountRepository for PostgresPaperAccountRepository {
    async fn load(&self, account_id: &str) -> Result<Option<PaperAccount>> {
        let row = sqlx::query_as::<_, PaperAccountRow>(
            "SELECT state FROM paper_accounts WHERE account_id = $1",
        )
        .bind(account_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|record| record.state.0))
    }

    async fn save(&self, account_id: &str, account: &PaperAccount) -> Result<()> {
        sqlx::query(
            "INSERT INTO paper_accounts (account_id, state, updated_at) \
             VALUES ($1, $2, NOW()) \
             ON CONFLICT (account_id) DO UPDATE SET \
             state = EXCLUDED.state, \
             updated_at = NOW()",
        )
        .bind(account_id)
        .bind(Json(account))
        .execute(&self.pool)
        .await?;

        Ok(())
    }
}

#[async_trait]
impl SyncJobRepository for PostgresSyncJobRepository {
    async fn insert(&self, job: &SyncJobRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO sync_jobs \
             (id, job_type, status, timeframe, requested_limit, requested_instruments, synced_instruments, details, error_message, started_at, completed_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(job.id)
        .bind(&job.job_type)
        .bind(&job.status)
        .bind(&job.timeframe)
        .bind(job.requested_limit)
        .bind(job.requested_instruments)
        .bind(job.synced_instruments)
        .bind(Json(&job.details))
        .bind(&job.error_message)
        .bind(job.started_at)
        .bind(job.completed_at)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<SyncJobRecord>> {
        let rows = sqlx::query_as::<_, SyncJobRow>(
            "SELECT id, job_type, status, timeframe, requested_limit, requested_instruments, synced_instruments, details, error_message, started_at, completed_at \
             FROM sync_jobs \
             ORDER BY started_at DESC \
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Into::into).collect())
    }
}

#[async_trait]
impl PaperTradeRunRepository for PostgresPaperTradeRunRepository {
    async fn insert(&self, run: &PaperTradeRunRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO paper_trade_runs \
             (id, account_id, symbol, asset_class, exchange, timeframe, horizon_minutes, candle_count, source, decision, account_snapshot, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(run.id)
        .bind(&run.account_id)
        .bind(&run.instrument.symbol)
        .bind(run.instrument.asset_class.to_string())
        .bind(run.instrument.exchange.clone())
        .bind(&run.timeframe)
        .bind(run.horizon_minutes)
        .bind(run.candle_count)
        .bind(&run.source)
        .bind(Json(&run.decision))
        .bind(Json(&run.account_snapshot))
        .bind(run.created_at)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn list_recent(
        &self,
        account_id: &str,
        limit: usize,
    ) -> Result<Vec<PaperTradeRunRecord>> {
        let rows = sqlx::query_as::<_, PaperTradeRunRow>(
            "SELECT id, account_id, symbol, asset_class, exchange, timeframe, horizon_minutes, candle_count, source, decision, account_snapshot, created_at \
             FROM paper_trade_runs \
             WHERE account_id = $1 \
             ORDER BY created_at DESC \
             LIMIT $2",
        )
        .bind(account_id)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(TryInto::try_into).collect()
    }
}

#[async_trait]
impl AnalysisRunRepository for PostgresAnalysisRunRepository {
    async fn insert(&self, run: &AnalysisRunRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO analysis_runs \
             (id, symbol, asset_class, exchange, timeframe, horizon_minutes, candle_count, source, decision, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(run.id)
        .bind(&run.instrument.symbol)
        .bind(run.instrument.asset_class.to_string())
        .bind(run.instrument.exchange.clone())
        .bind(&run.timeframe)
        .bind(run.horizon_minutes)
        .bind(run.candle_count)
        .bind(&run.source)
        .bind(Json(&run.decision))
        .bind(run.created_at)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<AnalysisRunRecord>> {
        let rows = sqlx::query_as::<_, AnalysisRunRow>(
            "SELECT id, symbol, asset_class, exchange, timeframe, horizon_minutes, candle_count, source, decision, created_at \
             FROM analysis_runs \
             ORDER BY created_at DESC \
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(TryInto::try_into).collect()
    }
}

#[async_trait]
impl BacktestRunRepository for PostgresBacktestRunRepository {
    async fn insert(&self, run: &BacktestRunRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO backtest_runs \
             (id, symbol, asset_class, exchange, timeframe, horizon_minutes, candle_count, source, result, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(run.id)
        .bind(&run.instrument.symbol)
        .bind(run.instrument.asset_class.to_string())
        .bind(run.instrument.exchange.clone())
        .bind(&run.timeframe)
        .bind(run.horizon_minutes)
        .bind(run.candle_count)
        .bind(&run.source)
        .bind(Json(&run.result))
        .bind(run.created_at)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<BacktestRunRecord>> {
        let rows = sqlx::query_as::<_, BacktestRunRow>(
            "SELECT id, symbol, asset_class, exchange, timeframe, horizon_minutes, candle_count, source, result, created_at \
             FROM backtest_runs \
             ORDER BY created_at DESC \
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(TryInto::try_into).collect()
    }
}

#[async_trait]
impl EvaluationRunRepository for PostgresEvaluationRunRepository {
    async fn insert(&self, run: &EvaluationRunRecord) -> Result<()> {
        sqlx::query(
            "INSERT INTO evaluation_runs \
             (id, evaluation_type, scope, request, result, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(run.id)
        .bind(&run.evaluation_type)
        .bind(&run.scope)
        .bind(Json(&run.request))
        .bind(Json(&run.result))
        .bind(run.created_at)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<EvaluationRunRecord>> {
        let rows = sqlx::query_as::<_, EvaluationRunRow>(
            "SELECT id, evaluation_type, scope, request, result, created_at \
             FROM evaluation_runs \
             ORDER BY created_at DESC \
             LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Into::into).collect())
    }
}
