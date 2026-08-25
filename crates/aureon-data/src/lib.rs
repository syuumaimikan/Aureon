//! Data normalisation, caching and storage operations.

pub mod accounts;
pub mod bootstrap;
pub mod config;
pub mod database;
pub mod error;
pub mod exchange;
pub mod holdings;
pub mod notifications;
pub mod postgres;
pub mod predictions;
pub mod repository;
pub mod strategies;
pub mod tax;

pub use accounts::PostgresAccountStore;
pub use bootstrap::seed_default_market_universe;
pub use config::DatabaseConfig;
pub use database::{connect, run_migrations};
pub use error::{DataError, Result};
pub use exchange::PostgresCredentialStore;
pub use holdings::PostgresHoldingStore;
pub use notifications::PostgresNotificationStore;
pub use postgres::{
    PostgresAnalysisRunRepository, PostgresBacktestRunRepository, PostgresCandleRepository,
    PostgresEvaluationRunRepository, PostgresInstrumentRepository, PostgresPaperAccountRepository,
    PostgresPaperTradeRunRepository, PostgresSyncJobRepository,
};
pub use predictions::{NoopPredictionLedger, PostgresPredictionLedger, PredictionLedger};
pub use repository::{
    AnalysisRunRecord, AnalysisRunRepository, BacktestRunRecord, BacktestRunRepository,
    CandleRepository, CandleWriteRequest, EvaluationRunRecord, EvaluationRunRepository,
    InstrumentRepository, PaperAccountRepository, PaperTradeRunRecord, PaperTradeRunRepository,
    SyncJobItem, SyncJobRecord, SyncJobRepository,
};
pub use strategies::PostgresStrategyStore;
pub use tax::PostgresTaxStore;

pub fn data_subsystem_ready() -> bool {
    true
}
