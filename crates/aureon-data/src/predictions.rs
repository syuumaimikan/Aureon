//! The prediction ledger: what the model said, and what happened.
//!
//! See the `0015` migration for why rows are written at forecast time and
//! never after, and why the ledger is not scoped to an account.

use async_trait::async_trait;
use aureon_prediction::scorecard::{Direction, Outcome, RecordedPrediction};
use chrono::{DateTime, Timelike, Utc};
use sqlx::{PgPool, Row};

#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error("{0}")]
    Backend(String),
}

type Result<T> = std::result::Result<T, LedgerError>;

/// Where forecasts are recorded and scored.
#[async_trait]
pub trait PredictionLedger: Send + Sync {
    /// Record a forecast. Silently ignores one already recorded for the same
    /// model, instrument, timeframe and minute — every chart load asks for a
    /// forecast, and the ledger is not a request log.
    async fn record(&self, prediction: &RecordedPrediction) -> Result<bool>;

    /// Forecasts whose horizon has closed but which have not been scored.
    async fn due(&self, now: DateTime<Utc>, limit: i64) -> Result<Vec<RecordedPrediction>>;

    /// Write an outcome against a recorded forecast.
    async fn resolve(&self, id: &str, outcome: &Outcome) -> Result<()>;

    /// Everything for a model, newest first, for scoring.
    async fn for_model(&self, model: &str, limit: i64) -> Result<Vec<RecordedPrediction>>;

    /// Which models the ledger holds anything for.
    async fn models(&self) -> Result<Vec<String>>;
}

#[derive(Clone)]
pub struct PostgresPredictionLedger {
    pool: PgPool,
}

impl PostgresPredictionLedger {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// `made_at` with seconds and below removed.
///
/// One forecast per model, per instrument, per timeframe, per minute. Every
/// chart load asks for a forecast, so without this a symbol left open in a
/// browser tab would fill the ledger with thousands of identical rows and
/// drown the calibration curve in whichever instrument someone was watching.
fn truncate_to_minute(at: DateTime<Utc>) -> DateTime<Utc> {
    at.with_second(0)
        .and_then(|at| at.with_nanosecond(0))
        // Only fails for values that cannot exist; the original is a safe
        // fallback because a duplicate row is better than a lost one.
        .unwrap_or(at)
}

fn backend(error: sqlx::Error) -> LedgerError {
    LedgerError::Backend(error.to_string())
}

fn direction_str(direction: Direction) -> &'static str {
    match direction {
        Direction::Up => "up",
        Direction::Down => "down",
        Direction::Flat => "flat",
    }
}

fn direction_from(value: &str) -> Direction {
    match value {
        "up" => Direction::Up,
        "down" => Direction::Down,
        _ => Direction::Flat,
    }
}

const COLUMNS: &str = "id, symbol, asset_class, exchange, timeframe, model, made_at, \
                       resolve_at, reference_price, probability_up, probability_down, \
                       expected_return, confidence, interval_low, interval_high, \
                       resolved_at, actual_price, actual_return, actual_direction, \
                       direction_correct, within_interval";

fn read(row: &sqlx::postgres::PgRow) -> RecordedPrediction {
    // An outcome exists only when every one of its parts does. A row with a
    // resolved timestamp but no price would otherwise become an outcome full
    // of defaults that scores as a flat, correct call.
    let outcome = match (
        row.get::<Option<DateTime<Utc>>, _>("resolved_at"),
        row.get::<Option<f64>, _>("actual_price"),
        row.get::<Option<f64>, _>("actual_return"),
        row.get::<Option<String>, _>("actual_direction"),
        row.get::<Option<bool>, _>("direction_correct"),
        row.get::<Option<bool>, _>("within_interval"),
    ) {
        (
            Some(resolved_at),
            Some(actual_price),
            Some(actual_return),
            Some(actual_direction),
            Some(direction_correct),
            Some(within_interval),
        ) => Some(Outcome {
            resolved_at,
            actual_price,
            actual_return,
            actual_direction: direction_from(&actual_direction),
            direction_correct,
            within_interval,
        }),
        _ => None,
    };

    RecordedPrediction {
        id: row.get("id"),
        symbol: row.get("symbol"),
        asset_class: row.get("asset_class"),
        exchange: row.get("exchange"),
        timeframe: row.get("timeframe"),
        model: row.get("model"),
        made_at: row.get("made_at"),
        resolve_at: row.get("resolve_at"),
        reference_price: row.get("reference_price"),
        probability_up: row.get("probability_up"),
        probability_down: row.get("probability_down"),
        expected_return: row.get("expected_return"),
        confidence: row.get("confidence"),
        interval_low: row.get("interval_low"),
        interval_high: row.get("interval_high"),
        outcome,
    }
}

#[async_trait]
impl PredictionLedger for PostgresPredictionLedger {
    async fn record(&self, prediction: &RecordedPrediction) -> Result<bool> {
        let done = sqlx::query(
            "INSERT INTO prediction_ledger \
             (id, symbol, asset_class, exchange, timeframe, model, made_at, made_minute, \
              resolve_at, reference_price, probability_up, probability_down, \
              expected_return, confidence, interval_low, interval_high) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16) \
             ON CONFLICT DO NOTHING",
        )
        .bind(&prediction.id)
        .bind(&prediction.symbol)
        .bind(&prediction.asset_class)
        .bind(&prediction.exchange)
        .bind(&prediction.timeframe)
        .bind(&prediction.model)
        .bind(prediction.made_at)
        // Truncated here rather than in an index expression; see the `0015`
        // migration for why Postgres will not index the function form.
        .bind(truncate_to_minute(prediction.made_at))
        .bind(prediction.resolve_at)
        .bind(prediction.reference_price)
        .bind(prediction.probability_up)
        .bind(prediction.probability_down)
        .bind(prediction.expected_return)
        .bind(prediction.confidence)
        .bind(prediction.interval_low)
        .bind(prediction.interval_high)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(done.rows_affected() > 0)
    }

    async fn due(&self, now: DateTime<Utc>, limit: i64) -> Result<Vec<RecordedPrediction>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM prediction_ledger \
             WHERE resolved_at IS NULL AND resolve_at <= $1 \
             ORDER BY resolve_at LIMIT $2"
        ))
        .bind(now)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows.iter().map(read).collect())
    }

    async fn resolve(&self, id: &str, outcome: &Outcome) -> Result<()> {
        sqlx::query(
            "UPDATE prediction_ledger SET \
               resolved_at = $2, actual_price = $3, actual_return = $4, \
               actual_direction = $5, direction_correct = $6, within_interval = $7 \
             WHERE id = $1 AND resolved_at IS NULL",
        )
        .bind(id)
        .bind(outcome.resolved_at)
        .bind(outcome.actual_price)
        .bind(outcome.actual_return)
        .bind(direction_str(outcome.actual_direction))
        .bind(outcome.direction_correct)
        .bind(outcome.within_interval)
        .execute(&self.pool)
        .await
        .map_err(backend)?;

        Ok(())
    }

    async fn for_model(&self, model: &str, limit: i64) -> Result<Vec<RecordedPrediction>> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM prediction_ledger \
             WHERE model = $1 ORDER BY made_at DESC LIMIT $2"
        ))
        .bind(model)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(backend)?;

        Ok(rows.iter().map(read).collect())
    }

    async fn models(&self) -> Result<Vec<String>> {
        let rows = sqlx::query("SELECT DISTINCT model FROM prediction_ledger ORDER BY model")
            .fetch_all(&self.pool)
            .await
            .map_err(backend)?;

        Ok(rows.iter().map(|row| row.get("model")).collect())
    }
}

/// A ledger that keeps nothing.
///
/// Used when persistence is off. Calibration needs history by definition, so
/// running without a database means there is no scorecard — reported as
/// "no data yet" rather than as a model with no track record, which would be
/// a claim about the model rather than about the deployment.
#[derive(Debug, Default)]
pub struct NoopPredictionLedger;

#[async_trait]
impl PredictionLedger for NoopPredictionLedger {
    async fn record(&self, _prediction: &RecordedPrediction) -> Result<bool> {
        Ok(false)
    }
    async fn due(&self, _now: DateTime<Utc>, _limit: i64) -> Result<Vec<RecordedPrediction>> {
        Ok(Vec::new())
    }
    async fn resolve(&self, _id: &str, _outcome: &Outcome) -> Result<()> {
        Ok(())
    }
    async fn for_model(&self, _model: &str, _limit: i64) -> Result<Vec<RecordedPrediction>> {
        Ok(Vec::new())
    }
    async fn models(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}
