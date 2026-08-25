//! Pulling a trading history from an exchange.
//!
//! The connector trait is deliberately narrow: fetch, and say what came back.
//! Everything downstream — cost basis, the year's figures, the portfolio —
//! works on [`Transaction`], so a connector's whole job is to produce those
//! and nothing else.
//!
//! # Why a sync and an import produce identical rows
//!
//! Both go through the same normalisation, and a transaction's id is derived
//! from its content. So a user who imports a CSV *and* connects the API gets
//! one row per trade rather than two — which matters because two would double
//! the year's realised gain, and nothing on screen would say so.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::credentials::Credentials;
use crate::error::Result;
use aureon_tax::Transaction;

/// What one sync produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncOutcome {
    pub transactions: Vec<Transaction>,
    /// Entries the connector could not turn into a transaction, described so
    /// a user can decide whether it matters. Never silently dropped.
    pub skipped: Vec<String>,
    /// How far the sync reached, so the next one resumes rather than
    /// re-reading years of history on every run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<DateTime<Utc>>,
    /// What the exchange said the key is allowed to do, when it will say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<String>,
}

impl SyncOutcome {
    pub fn is_complete(&self) -> bool {
        self.skipped.is_empty()
    }
}

/// One exchange's read-only API.
#[async_trait]
pub trait ExchangeConnector: Send + Sync {
    /// The venue id, matching the CSV format id so a synced row and an
    /// imported one land under the same exchange in a breakdown.
    fn id(&self) -> &'static str;

    fn label(&self) -> &'static str;

    /// Whether this venue needs a third credential beyond key and secret.
    fn needs_passphrase(&self) -> bool {
        false
    }

    /// Check the credentials before storing them.
    ///
    /// Called at the point a user adds a key, so a typo or an over-privileged
    /// key is caught while they are still looking at the screen rather than
    /// at the first scheduled sync.
    async fn verify(&self, credentials: &Credentials) -> Result<Option<String>>;

    /// Fetch history from `since` onwards.
    ///
    /// `since` is the previous sync's `through`. A connector may return more
    /// than was asked for — deduplication happens on content, so an overlap is
    /// harmless and a gap is not.
    async fn fetch(
        &self,
        credentials: &Credentials,
        since: Option<DateTime<Utc>>,
    ) -> Result<SyncOutcome>;
}

/// How far back a first sync reaches when nothing is stored yet.
///
/// Most exchanges will not serve an unbounded range, and a first sync that
/// silently started last month would leave a user with a cost basis missing
/// its acquisitions — which overstates every later gain.
pub const FIRST_SYNC_LOOKBACK_DAYS: i64 = 365 * 5;

/// The window a sync starts from.
pub fn window_start(since: Option<DateTime<Utc>>) -> DateTime<Utc> {
    since.unwrap_or_else(|| Utc::now() - chrono::Duration::days(FIRST_SYNC_LOOKBACK_DAYS))
}

/// Re-fetch a little before where the last sync ended.
///
/// Exchanges backfill: a trade can appear in the history slightly after it
/// happened, and resuming exactly at the last timestamp would step over it.
/// The overlap costs a few duplicate rows, which content-derived ids discard.
pub fn resume_from(through: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
    through.map(|moment| moment - chrono::Duration::hours(24))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_sync_reaches_back_years_rather_than_weeks() {
        // A sync that quietly started last month leaves a cost basis missing
        // its acquisitions, which overstates every later gain.
        let start = window_start(None);
        let years = (Utc::now() - start).num_days() / 365;
        assert!(years >= 4, "a first sync only reached back {years} years");
    }

    #[test]
    fn a_later_sync_starts_where_the_last_one_ended() {
        let last = Utc::now() - chrono::Duration::days(30);
        assert_eq!(window_start(Some(last)), last);
    }

    #[test]
    fn resuming_overlaps_the_previous_window() {
        // Exchanges backfill. Resuming exactly at the last timestamp steps
        // over a trade that arrived late, and a missing acquisition is far
        // worse than a duplicate one — duplicates are discarded by id.
        let through = Utc::now();
        let resume = resume_from(Some(through)).unwrap();
        assert!(resume < through);
        assert!((through - resume).num_hours() >= 24);
    }

    #[test]
    fn nothing_to_resume_from_means_a_first_sync() {
        assert_eq!(resume_from(None), None);
        assert!(window_start(resume_from(None)) < Utc::now() - chrono::Duration::days(365));
    }

    #[test]
    fn an_outcome_with_skipped_entries_is_not_complete() {
        let mut outcome = SyncOutcome::default();
        assert!(outcome.is_complete());
        outcome
            .skipped
            .push("a lending entry with no counterparty".to_string());
        assert!(!outcome.is_complete());
    }
}
