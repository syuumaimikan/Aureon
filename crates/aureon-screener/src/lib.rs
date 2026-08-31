//! Screening and scanning: turning a universe of candles into a shortlist.
//!
//! Two features share this crate because they share their arithmetic. The
//! screener answers a question the user asked — "RSI under 30 and volume
//! above twice normal" — and the scanner answers one nobody asked, surfacing
//! whatever is unusual today. Both read the same [`InstrumentMetrics`], which
//! is computed once per instrument from its candles.
//!
//! Nothing here does I/O. The caller fetches the candles; this crate decides
//! what they mean. That keeps every threshold in this file testable against a
//! series constructed to sit either side of it, which matters because a
//! screener whose thresholds are wrong is not obviously wrong — it just
//! quietly returns the wrong companies.
//!
//! # What this is not
//!
//! A scanner result is an observation that something is statistically
//! unusual, and unusual is not the same as significant. A volume spike is a
//! reason to go and read the news, not a conclusion about where the price is
//! going. Every signal carries the measurement that produced it so a reader
//! can judge it, and none of them carries a recommendation.

pub mod metrics;
pub mod scan;
pub mod screen;
#[cfg(test)]
mod test_support;

pub use metrics::{compute_metrics, InstrumentMetrics, MetricField};
pub use scan::{scan, ScanSettings, ScanSignal, SignalKind};
pub use screen::{matches, Comparison, Criterion, ScreenRequest};
