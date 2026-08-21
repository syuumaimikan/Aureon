use async_trait::async_trait;
use aureon_backtest::BacktestResult;
use aureon_core::{Candle, InstrumentId, Timeframe};
use aureon_market::{HistoricalBarsRequest, MarketInstrument};
use aureon_paper_trading::PaperAccount;
use aureon_portfolio::SignalDecision;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::error::Result;

#[derive(Debug, Clone)]
pub struct CandleWriteRequest {
    pub instrument: InstrumentId,
    pub timeframe: Timeframe,
    pub candles: Vec<Candle>,
}

#[async_trait]
pub trait InstrumentRepository: Send + Sync {
    async fn upsert_many(&self, instruments: &[MarketInstrument]) -> Result<()>;
    async fn list_all(&self) -> Result<Vec<MarketInstrument>>;
}

#[async_trait]
pub trait CandleRepository: Send + Sync {
    async fn insert_many(&self, request: &CandleWriteRequest) -> Result<()>;
    async fn find_historical(&self, request: &HistoricalBarsRequest) -> Result<Vec<Candle>>;
}

#[async_trait]
pub trait PaperAccountRepository: Send + Sync {
    async fn load(&self, account_id: &str) -> Result<Option<PaperAccount>>;
    async fn save(&self, account_id: &str, account: &PaperAccount) -> Result<()>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperTradeRunRecord {
    pub id: Uuid,
    pub account_id: String,
    pub instrument: InstrumentId,
    pub timeframe: String,
    pub horizon_minutes: i32,
    pub candle_count: i32,
    pub source: String,
    pub decision: SignalDecision,
    pub account_snapshot: PaperAccount,
    pub created_at: DateTime<Utc>,
}

#[async_trait]
pub trait PaperTradeRunRepository: Send + Sync {
    async fn insert(&self, run: &PaperTradeRunRecord) -> Result<()>;
    async fn list_recent(&self, account_id: &str, limit: usize)
        -> Result<Vec<PaperTradeRunRecord>>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncJobItem {
    pub symbol: String,
    pub asset_class: String,
    pub stored_candles: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncJobRecord {
    pub id: Uuid,
    pub job_type: String,
    pub status: String,
    pub timeframe: String,
    pub requested_limit: i32,
    pub requested_instruments: i32,
    pub synced_instruments: i32,
    pub details: Vec<SyncJobItem>,
    pub error_message: Option<String>,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

#[async_trait]
pub trait SyncJobRepository: Send + Sync {
    async fn insert(&self, job: &SyncJobRecord) -> Result<()>;
    async fn list_recent(&self, limit: usize) -> Result<Vec<SyncJobRecord>>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisRunRecord {
    pub id: Uuid,
    pub instrument: InstrumentId,
    pub timeframe: String,
    pub horizon_minutes: i32,
    pub candle_count: i32,
    pub source: String,
    pub decision: SignalDecision,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestRunRecord {
    pub id: Uuid,
    pub instrument: InstrumentId,
    pub timeframe: String,
    pub horizon_minutes: i32,
    pub candle_count: i32,
    pub source: String,
    pub result: BacktestResult,
    pub created_at: DateTime<Utc>,
}

#[async_trait]
pub trait AnalysisRunRepository: Send + Sync {
    async fn insert(&self, run: &AnalysisRunRecord) -> Result<()>;
    async fn list_recent(&self, limit: usize) -> Result<Vec<AnalysisRunRecord>>;
}

#[async_trait]
pub trait BacktestRunRepository: Send + Sync {
    async fn insert(&self, run: &BacktestRunRecord) -> Result<()>;
    async fn list_recent(&self, limit: usize) -> Result<Vec<BacktestRunRecord>>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationRunRecord {
    pub id: Uuid,
    pub evaluation_type: String,
    pub scope: String,
    pub request: Value,
    pub result: Value,
    pub created_at: DateTime<Utc>,
}

#[async_trait]
pub trait EvaluationRunRepository: Send + Sync {
    async fn insert(&self, run: &EvaluationRunRecord) -> Result<()>;
    async fn list_recent(&self, limit: usize) -> Result<Vec<EvaluationRunRecord>>;
}
